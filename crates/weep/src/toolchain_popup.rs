//! Fleet's toolchain selector (`select-toolchain`, M10), in the form the
//! forms probe caught for Node.js (`docs/fleet-probe.md`, "M10:
//! toolchains"): the Goto frame titled "Toolchains", a search field that
//! filters the rows, then 26 px rows. Row 1 is the add row ("Add Node.js
//! Interpreter..." in Fleet; "Add Rust Toolchain..." here) with a
//! right-aligned "Edit in settings.json" link; each toolchain is a row of a
//! check column (the current one checked), its name and its path in the
//! secondary colour. The current row is selected first. The frame, field
//! and rows are the Run & Debug popup's measured pieces (batch 13) on the
//! Goto measurements, which the probe's shot matches (680 wide at 64, 26 px
//! pitch, 24 px wash inset 7.5).

use crate::actions::{PopupConfirm, PopupDown, PopupUp};
use crate::assets::icon;
use crate::input::{InputEvent, TextInput};
use crate::list_popup::{tui_cols, tui_input_row, tui_row, tui_top, TuiRow};
use crate::scrollbar::{popup_list, popup_max_height};
use crate::search_tool::frame;
use crate::skin::{self, Cell, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    deferred, div, point, prelude::*, px, AnyElement, App, BoxShadow, Context, ElementId, Entity,
    EventEmitter, FocusHandle, Focusable, FontWeight, Render, ScrollHandle, SharedString, Window,
};

/// A toolchain row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolchainItem {
    /// What choosing it hands back (the toolchain's key).
    pub key: String,
    /// "Rust 1.95.0".
    pub name: String,
    /// Its program's path, in the secondary colour.
    pub path: String,
    pub current: bool,
    /// A toolchain the workspace pins and nobody installed (WEEP's own
    /// row; Fleet's list has none).
    pub missing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolchainPopupEvent {
    /// The add row.
    Add,
    /// The "Edit in settings.json" link.
    EditSettings,
    Choose(String),
    /// A missing toolchain's row: its key.
    Missing(String),
    Cancel,
}

/// A visible row: the add row or an item's index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Add,
    Item(usize),
}

pub struct ToolchainPopup {
    add_label: SharedString,
    items: Vec<ToolchainItem>,
    input: Entity<TextInput>,
    rows: Vec<Row>,
    selected: usize,
    focus_handle: FocusHandle,
    /// The rows' scroll: a row each, so the selected one is its item.
    scroll: ScrollHandle,
}

impl EventEmitter<ToolchainPopupEvent> for ToolchainPopup {}

impl Focusable for ToolchainPopup {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

/// The rows `query` leaves: the add row always, then the items whose name
/// or path holds it (case aside).
fn filter(items: &[ToolchainItem], query: &str) -> Vec<Row> {
    let q = query.trim().to_lowercase();
    std::iter::once(Row::Add)
        .chain(
            items
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    q.is_empty()
                        || t.name.to_lowercase().contains(&q)
                        || t.path.to_lowercase().contains(&q)
                })
                .map(|(ix, _)| Row::Item(ix)),
        )
        .collect()
}

impl ToolchainPopup {
    pub fn new(
        add_label: impl Into<SharedString>,
        items: Vec<ToolchainItem>,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.tui_prompt = false;
            input
        });
        cx.subscribe(&input, Self::on_input).detach();
        let mut popup = ToolchainPopup {
            add_label: add_label.into(),
            items,
            input,
            rows: Vec::new(),
            selected: 0,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        };
        popup.refilter(cx);
        popup
    }

    /// New items in place (their versions arrived), the query kept.
    pub fn set_items(&mut self, items: Vec<ToolchainItem>, cx: &mut Context<Self>) {
        let was = self.selected_key();
        self.items = items;
        self.refilter(cx);
        if let Some(key) = was {
            if let Some(ix) = self.position_of(&key) {
                self.selected = ix;
            }
        }
    }

    fn selected_key(&self) -> Option<String> {
        match self.rows.get(self.selected) {
            Some(Row::Item(ix)) => Some(self.items[*ix].key.clone()),
            _ => None,
        }
    }

    fn position_of(&self, key: &str) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| matches!(r, Row::Item(ix) if self.items[*ix].key == key))
    }

    fn on_input(&mut self, _: Entity<TextInput>, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => self.refilter(cx),
            InputEvent::Submit { .. } => self.confirm_selected(cx),
            InputEvent::Cancel => cx.emit(ToolchainPopupEvent::Cancel),
            _ => {}
        }
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).text().to_string();
        self.rows = filter(&self.items, &query);
        // The current toolchain is selected first (the probe), else the
        // first toolchain that matches, else the add row.
        let current = self
            .rows
            .iter()
            .position(|r| matches!(r, Row::Item(ix) if self.items[*ix].current));
        self.selected = current.unwrap_or(if self.rows.len() > 1 { 1 } else { 0 });
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.rows.len() as isize;
        if len > 0 {
            self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
            self.scroll.scroll_to_item(self.selected);
            cx.notify();
        }
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, cx);
    }

    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(1, cx);
    }

    fn confirm(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        self.confirm_selected(cx);
    }

    fn confirm_selected(&mut self, cx: &mut Context<Self>) {
        let event = match self.rows.get(self.selected) {
            Some(Row::Add) => ToolchainPopupEvent::Add,
            Some(Row::Item(ix)) => {
                let item = &self.items[*ix];
                if item.missing {
                    ToolchainPopupEvent::Missing(item.key.clone())
                } else {
                    ToolchainPopupEvent::Choose(item.key.clone())
                }
            }
            None => return,
        };
        cx.emit(event);
    }

    fn click(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix;
        self.confirm_selected(cx);
    }

    fn hover(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.selected != ix {
            self.selected = ix;
            cx.notify();
        }
    }

    /// A row in the Fleet skin: the check column, the name, the path in the
    /// secondary colour; the add row's link at the right.
    fn render_row(&self, ix: usize, theme: &Theme, m: &Metrics, cx: &Context<Self>) -> AnyElement {
        let row = self.rows[ix];
        let selected = ix == self.selected;
        let text_color = if selected {
            theme.list_text_focused
        } else {
            theme.list_text
        };
        let (current, name, path): (bool, SharedString, Option<SharedString>) = match row {
            Row::Add => (false, self.add_label.clone(), None),
            Row::Item(i) => {
                let t = &self.items[i];
                (
                    t.current,
                    t.name.clone().into(),
                    Some(t.path.clone().into()),
                )
            }
        };
        let click = cx.entity();
        let hover = cx.entity();
        let link = cx.entity();
        div()
            .h(px(m.goto_row_pitch))
            .flex_shrink_0()
            .child(
                div()
                    .id(ElementId::NamedInteger("toolchain-row".into(), ix as u64))
                    .h(px(m.goto_row_height))
                    .px(px(m.popup_row_pad_x))
                    .flex()
                    .items_center()
                    .gap(px(m.popup_row_icon_gap))
                    .rounded(px(m.popup_row_radius))
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_color(text_color)
                    .when(selected, |d| d.bg(theme.list_bg_focused))
                    .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_mouse_move(move |_, _, cx| hover.update(cx, |this, cx| this.hover(ix, cx)))
                    .on_click(move |_, _, cx| click.update(cx, |this, cx| this.click(ix, cx)))
                    .child(div().w(px(m.icon_size)).flex_shrink_0().when(current, |d| {
                        d.child(icon("weep/check", m.icon_size, text_color))
                    }))
                    .child(div().flex_shrink_0().child(name))
                    .children(path.map(|p| {
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_color(theme.text_secondary)
                            .child(crate::label::fitted(p))
                    }))
                    .child(div().flex_1())
                    .when(row == Row::Add, |d| {
                        d.child(
                            div()
                                .id("toolchain-edit-settings")
                                .flex_shrink_0()
                                .text_color(theme.link)
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    link.update(cx, |_, cx| {
                                        cx.emit(ToolchainPopupEvent::EditSettings)
                                    })
                                })
                                .child("Edit in settings.json"),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for ToolchainPopup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let viewport = window.viewport_size();
        let margin = px(m.island_margin);
        let width = px(m.goto_width).min(viewport.width - margin * 2.);
        let left = (viewport.width - width) / 2.;
        let field_focused = self.input.read(cx).is_focused(window);
        let rows: Vec<_> = (0..self.rows.len())
            .map(|ix| self.render_row(ix, &theme, &m, cx))
            .collect();
        let close = cx.entity();
        deferred(
            div()
                .id("toolchain-popup")
                .key_context("Popup")
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::up))
                .on_action(cx.listener(Self::down))
                .on_action(cx.listener(Self::confirm))
                .on_mouse_down_out(move |_, _, cx| {
                    close.update(cx, |_, cx| cx.emit(ToolchainPopupEvent::Cancel));
                })
                .occlude()
                .absolute()
                .left(left)
                .top(px(m.goto_top))
                .w(width)
                // In a window too low for its rows the popup ends above the
                // window's edge and the rows scroll.
                .max_h(popup_max_height(viewport, &m))
                .flex()
                .flex_col()
                .rounded(px(m.popup_radius))
                .border_1()
                .border_color(theme.popup_border)
                .bg(theme.popup_goto_bg)
                .font_family(theme.ui_font.clone())
                .text_size(px(m.ui_font_size))
                .text_color(theme.popup_text)
                .overflow_hidden()
                .shadow(vec![BoxShadow {
                    color: theme.shadow_medium,
                    offset: point(px(0.), px(m.popup_shadow_offset_y)),
                    blur_radius: px(m.popup_shadow_blur),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .child(
                    div()
                        .h(px(m.run_popup_title_height))
                        .pb(px(m.run_popup_title_lift))
                        .px(px(m.goto_pad + m.popup_row_pad_x - 1.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Toolchains"),
                )
                .child(
                    div().px(px(m.goto_pad - 1.)).flex_shrink_0().flex().child(
                        frame(field_focused, window, &theme, &m)
                            .pl(px(m.goto_pad))
                            .child(div().flex_1().min_w_0().h_full().child(self.input.clone())),
                    ),
                )
                .child(
                    popup_list(
                        div()
                            .id("toolchain-rows")
                            .px(px(m.goto_pad - 1.))
                            .pb(px(m.run_popup_bottom_pad))
                            .flex()
                            .flex_col()
                            .children(rows),
                        "toolchain-scrollbar",
                        &self.scroll,
                        &theme,
                        &m,
                    )
                    .mt(px(m.run_popup_header_gap)),
                ),
        )
        .into_any_element()
    }
}

impl ToolchainPopup {
    /// The tui skin: a box titled "Toolchains", the `›` input row, then a
    /// row each: a `✓` cell on the current one, the name, the path dim; the
    /// add row's link in the link colour at its end.
    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let bg = theme.popup_goto_bg;
        let cols = tui_cols(m.goto_width, cell, window);
        let inner = cols - 2;
        let field_focused = self.input.read(cx).is_focused(window);
        let mut body_rows: Vec<AnyElement> = Vec::new();
        for (ix, row) in self.rows.iter().copied().enumerate() {
            let selected = ix == self.selected;
            let (mark, title, detail) = match row {
                Row::Add => (" ", self.add_label.to_string(), None),
                Row::Item(i) => {
                    let t = &self.items[i];
                    (
                        if t.current { "✓" } else { " " },
                        t.name.clone(),
                        Some(SharedString::from(t.path.clone())),
                    )
                }
            };
            let mut r = TuiRow::text(title);
            r.glyph = Some((mark, theme.text_primary));
            r.detail = detail;
            let click = cx.entity();
            let hover = cx.entity();
            let link = cx.entity();
            let el = tui_row(
                ElementId::NamedInteger("toolchain-row".into(), ix as u64),
                r,
                if row == Row::Add { inner - 22 } else { inner },
                selected,
                cell,
                &theme,
            )
            .on_mouse_move(move |_, _, cx| hover.update(cx, |this, cx| this.hover(ix, cx)))
            .on_click(move |_, _, cx| click.update(cx, |this, cx| this.click(ix, cx)));
            let el = if row == Row::Add {
                div()
                    .flex()
                    .w(cell.cols(inner))
                    .h(px(cell.h))
                    .flex_shrink_0()
                    .when(selected, |d| d.bg(theme.list_bg_focused))
                    .child(el)
                    .child(
                        div()
                            .id("toolchain-edit-settings")
                            .w(cell.cols(22))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .pr(cell.cols(1))
                            .whitespace_nowrap()
                            .text_color(theme.link)
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                link.update(cx, |_, cx| cx.emit(ToolchainPopupEvent::EditSettings))
                            })
                            .child("Edit in settings.json"),
                    )
                    .into_any_element()
            } else {
                el.into_any_element()
            };
            body_rows.push(el);
        }
        let rows = 4 + self.rows.len();
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .child(tui_input_row(
                "›",
                field_focused,
                self.input.clone(),
                Vec::new(),
                &theme,
                cell,
            ))
            .child(div().h(px(cell.h)).flex_shrink_0())
            .children(body_rows)
            .into_any_element();
        let close = cx.entity();
        let boxed = skin::boxed(
            cell,
            cols,
            rows,
            vec![skin::title("Toolchains", theme.text_primary)],
            vec![2],
            body,
            bg,
            theme.border_focused,
            &theme,
            m,
        )
        .occlude()
        .child(skin::edge_strip(
            cell,
            rows - 1,
            2,
            cols.saturating_sub(4),
            skin::hints(&[("⏎", "choose"), ("esc", "close")], &theme),
            bg,
        ));
        deferred(
            div()
                .id("toolchain-popup")
                .key_context("Popup")
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::up))
                .on_action(cx.listener(Self::down))
                .on_action(cx.listener(Self::confirm))
                .on_mouse_down_out(move |_, _, cx| {
                    close.update(cx, |_, cx| cx.emit(ToolchainPopupEvent::Cancel));
                })
                .absolute()
                .left(skin::centred_x(window.viewport_size().width, cols, cell))
                .top(cell.rows(tui_top(cell, &m)))
                .child(boxed),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, name: &str, path: &str) -> ToolchainItem {
        ToolchainItem {
            key: key.into(),
            name: name.into(),
            path: path.into(),
            current: false,
            missing: false,
        }
    }

    #[test]
    fn the_add_row_stays_and_the_query_filters_names_and_paths() {
        let items = vec![
            item(
                "stable",
                "Rust 1.100.0",
                "~/.rustup/toolchains/stable/bin/cargo",
            ),
            item("PATH", "Rust 1.95.0", "/usr/bin/cargo"),
        ];
        assert_eq!(
            filter(&items, ""),
            vec![Row::Add, Row::Item(0), Row::Item(1)]
        );
        assert_eq!(filter(&items, "1.95"), vec![Row::Add, Row::Item(1)]);
        assert_eq!(filter(&items, "RUSTUP"), vec![Row::Add, Row::Item(0)]);
        assert_eq!(filter(&items, "nothing"), vec![Row::Add]);
    }
}
