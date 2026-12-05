//! A text tab's label (the editor's tabs, the panels' tool tabs), as wide
//! selected as not.

use gpui::{div, prelude::*, Div, FontWeight, SharedString};

/// The label lays out its text semibold in both states, as the selected
/// tab shows it (Windows probe: 3 px wider than regular). Unselected, that
/// text is invisible and the regular one is centred over it, so selecting a
/// tab moves none of its neighbours. Styles set on the returned div
/// (italic, a strike) reach both.
pub fn label(text: SharedString, selected: bool) -> Div {
    div()
        .relative()
        .flex_shrink_0()
        .whitespace_nowrap()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .when(!selected, |d| d.invisible())
                .child(text.clone()),
        )
        .when(!selected, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(text),
            )
        })
}
