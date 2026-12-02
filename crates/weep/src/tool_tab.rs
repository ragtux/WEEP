//! Text tabs in Fleet's panel headers and Settings scope selector.

use crate::theme::{device_line, Metrics, Theme};
use gpui::{div, prelude::*, px, Div, FontWeight, SharedString, Window};

pub fn surface(selected: bool, theme: &Theme, m: &Metrics, window: &Window) -> Div {
    let border = device_line(window, m.panel_tab_border);
    let pad = if cfg!(windows) {
        px(m.panel_tab_pad_x)
    } else {
        px(m.panel_tab_pad_x) - border
    };
    div()
        .h(px(m.panel_tab_height))
        .px(pad)
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(m.panel_tab_icon_gap))
        .rounded(px(m.panel_tab_radius))
        .border(border)
        .border_color(if selected {
            theme.tab_border_selected
        } else {
            gpui::transparent_black()
        })
        .text_color(if selected {
            theme.tab_text_selected
        } else {
            theme.tab_text
        })
        .when(selected, |d| d.bg(theme.tab_bg_selected))
        .cursor_pointer()
}

pub fn label(text: SharedString, selected: bool) -> Div {
    // Both states lay out the same semibold text. The lighter face is centred
    // within that allocation, so selecting a tab cannot move its neighbours.
    div()
        .relative()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .when(!selected, |d| d.invisible())
                .child(text.clone()),
        )
        .when(!selected, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .text_center()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(text),
            )
        })
}
