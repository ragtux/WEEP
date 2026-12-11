//! M10 (start-forms): the editor's empty pane in Fleet's form
//! (`docs/fleet-probe.md`, "M10 forms: start-forms"). Three shortcut tiles
//! (`tileButton.*`) with the keymap's chords, over "No recent files" and its
//! hint, or over "Recent Files": the recent files as rows, the first one
//! selected, Up and Down to move and Enter to open while the pane has the
//! focus. The column sits 10 under the island's top and 30 % down what is
//! left. The tui skin keeps its own welcome (`render_tui_welcome`), with
//! the same recent files under its chords (`render_tui_recent`).

use super::{display_path, Workspace};
use crate::actions::{PopupConfirm, PopupDown, PopupUp};
use crate::assets::{file_icon, icon};
use crate::focus_cycle::{FocusNext, FocusPrev};
use crate::theme::{metrics::RECENT_MAX_ROWS, Metrics, Theme};
use gpui::{div, prelude::*, px, Context, Div, ElementId, FontWeight, SharedString, Window};
use std::path::{Path, PathBuf};

/// Fleet's three tiles: the action's id (its chord from the keymap) and the
/// label (`editor-empty-tiles.png`).
pub const EDITOR_TILES: [(&str, &str); 3] = [
    ("goto/everything", "Go To..."),
    ("goto/action", "Actions..."),
    ("new-file", "New File..."),
];

/// The recent files the list shows: newest first, once each, those still
/// on disk (`exists`), at most `max`.
pub fn recent_rows(recent: &[PathBuf], exists: impl Fn(&Path) -> bool, max: usize) -> Vec<PathBuf> {
    let mut rows: Vec<PathBuf> = Vec::new();
    for path in recent {
        if rows.len() == max {
            break;
        }
        if !rows.contains(path) && exists(path) {
            rows.push(path.clone());
        }
    }
    rows
}

/// The selection after Up (`-1`) or Down (`+1`) in a list of `len` rows:
/// it stops at either end, as Fleet's lists do (the lists' one stepping,
/// `list.rs`; the startup page's rows step so too).
pub fn step_selection(selected: usize, delta: isize, len: usize) -> usize {
    let mv = if delta < 0 {
        crate::list::Move::Up
    } else {
        crate::list::Move::Down
    };
    crate::list::step(Some(selected), len, mv, 1).unwrap_or(0)
}

/// `text` cut to `cols` cells in the middle, a `…` where it was cut: the
/// tui skin's form of Fleet's middle-shortened path (one char a cell).
pub fn fit_middle(text: &str, cols: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= cols {
        return text.to_string();
    }
    if cols == 0 {
        return String::new();
    }
    let keep = cols - 1;
    let head = keep.div_ceil(2);
    let tail = keep / 2;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

/// `text` on one line, shortened in the middle with "..." when it does not
/// fit, its start and end kept equally wide ("~/bstore2/r...rc/client.rs").
pub fn middle_truncated(text: &str, color: gpui::Hsla) -> Div {
    div().min_w_0().overflow_hidden().text_color(color).child(
        crate::label::fitted(text.to_string())
            .ellipsis(TILE_ELLIPSIS)
            .middle(),
    )
}

/// A tile's line of text in a narrow tile: cut at its end with "...", and
/// gone once not even its first character and the "..." fit, as Fleet's
/// tiles in a narrow island ("Go T...", "Ctrl+...", then blank).
pub fn tile_text(text: impl Into<SharedString>) -> Div {
    div().min_w_0().overflow_hidden().child(
        crate::label::fitted(text.into())
            .ellipsis(TILE_ELLIPSIS)
            .vanishing(),
    )
}

/// What Fleet's empty pane cuts a tile's line and a recent path with.
const TILE_ELLIPSIS: &str = "...";

/// A tile: a hint line (the chord, or an icon on the startup page) over the
/// label, Fleet's `tileButton.off.*` colours.
pub fn tile(
    id: ElementId,
    hint: gpui::AnyElement,
    label: &str,
    theme: &Theme,
    m: &Metrics,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .h(px(m.tile_height))
        .px(px(m.tile_pad))
        .py(px(m.tile_pad))
        .flex()
        .flex_col()
        .gap(px(m.tile_line_gap))
        .rounded(px(m.tile_radius))
        .bg(theme.tile_bg)
        .relative()
        // The border over the fill, not in the layout: the text stays 16
        // in whether a theme draws one (light) or not (dark).
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(px(m.tile_radius))
                .border_1()
                .border_color(theme.tile_border),
        )
        .hover(|s| s.bg(theme.tile_bg_hovered))
        .active(|s| s.bg(theme.tile_bg_pressed))
        .cursor_pointer()
        .whitespace_nowrap()
        .overflow_hidden()
        .child(
            div()
                .h(px(m.tile_line))
                .min_w_0()
                .flex()
                .items_center()
                .child(hint),
        )
        .child(
            div()
                .h(px(m.tile_line))
                .min_w_0()
                .flex()
                .items_center()
                .text_color(theme.tile_text)
                .child(tile_text(label.to_string())),
        )
}

impl Workspace {
    pub(super) fn empty_pane_rows(&self) -> Vec<PathBuf> {
        recent_rows(&self.recent, |p| p.is_file(), RECENT_MAX_ROWS)
    }

    /// The body of a split with no tab, Fleet's branch.
    pub(super) fn render_empty_pane(
        &self,
        p: usize,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let rows = self.empty_pane_rows();
        let selected = self.panes[p]
            .recent_selected
            .min(rows.len().saturating_sub(1));
        let entity = cx.entity();
        // The row is 620 wide while the island leaves it room, and shares
        // what there is among the three tiles alike below that.
        let tiles = div().w_full().flex().gap(px(m.tile_gap)).children(
            EDITOR_TILES.iter().enumerate().map(|(k, (action, label))| {
                let chord = crate::keymap::hint_for(cx, action).unwrap_or_default();
                let action = *action;
                let handle = &self.panes[p].tile_focus[k];
                let focused = handle.is_focused(window);
                // A tile pressed by a key runs its action as a click does,
                // from the pane (its keys are the workspace's).
                let pane_focus = self.panes[p].focus_handle.clone();
                let tile = tile(
                    ElementId::Name(format!("empty-tile-{action}").into()),
                    tile_text(chord)
                        .text_color(theme.tile_text_hint)
                        .into_any_element(),
                    label,
                    theme,
                    m,
                )
                .flex_1()
                .min_w_0()
                .on_click(move |_, window, cx| {
                    if let Some(action) = crate::keymap::action_for(action) {
                        window.dispatch_action(action, cx);
                    }
                });
                crate::focus_cycle::ring(
                    crate::focus_cycle::stop(tile, handle, move |window, cx| {
                        if let Some(action) = crate::keymap::action_for(action) {
                            pane_focus.focus(window, cx);
                            window.dispatch_action(action, cx);
                        }
                    }),
                    focused,
                    m.tile_radius,
                    theme,
                    m,
                )
            }),
        );
        let below = if rows.is_empty() {
            div()
                .w_full()
                .pt(px(m.empty_pane_title_gap))
                .pl(px(m.tile_pad))
                .flex()
                .flex_col()
                .gap(px(m.empty_pane_hint_gap))
                .child(
                    div()
                        .h(px(m.empty_panel_title_line))
                        .flex()
                        .items_center()
                        .text_size(px(m.empty_pane_title_size))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(tile_text("No recent files")),
                )
                .child(
                    div()
                        .h(px(m.empty_panel_text_line))
                        .flex()
                        .items_center()
                        .text_color(theme.text_secondary)
                        .child(tile_text("Search files with 'Goto' or create a new file")),
                )
        } else {
            div()
                .w_full()
                .pt(px(m.recent_header_gap))
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(m.empty_panel_text_line))
                        .pl(px(m.recent_header_inset))
                        .flex()
                        .items_center()
                        .text_color(theme.text_secondary)
                        .child("Recent Files"),
                )
                .child(div().h(px(m.recent_list_gap)))
                .child(div().flex().flex_col().gap(px(m.recent_row_gap)).children(
                    rows.into_iter().enumerate().map(|(ix, path)| {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let entity = entity.clone();
                        let open = path.clone();
                        div()
                            .id(ElementId::NamedInteger("empty-recent".into(), ix as u64))
                            .h(px(m.recent_row_height))
                            .px(px(m.recent_row_pad))
                            .flex()
                            .items_center()
                            .gap(px(m.popup_row_icon_gap))
                            .rounded(px(m.popup_row_radius))
                            .cursor_pointer()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .when(ix == selected, |d| d.bg(theme.list_bg_focused))
                            .when(ix != selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                            .child(
                                icon(file_icon(&name), m.icon_size, theme.icon_secondary)
                                    .flex_shrink_0(),
                            )
                            // The path gives way first, cut in its middle
                            // down to "...", then the name at its end.
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_color(theme.text_primary)
                                    .child(crate::label::fitted(name).ellipsis(TILE_ELLIPSIS)),
                            )
                            .child(div().flex_1().min_w_0().child(middle_truncated(
                                &display_path(&path),
                                theme.list_text_secondary,
                            )))
                            .on_click(move |_, _, cx| {
                                let open = open.clone();
                                entity.update(cx, |this, cx| {
                                    this.active_pane = p;
                                    this.panes[p].recent_selected = 0;
                                    this.open_path(open, false, cx);
                                    this.focus_active_editor(cx);
                                });
                            })
                    }),
                ))
        };
        // 10 from the island's top, then 30 % of what is left above the
        // column and 70 % under it (`EMPTY_PANE_TOP`).
        let mut above = div();
        above.style().flex_grow = Some(crate::theme::metrics::EMPTY_PANE_TOP_SHARE);
        above.style().flex_shrink = Some(1.);
        above.style().flex_basis = Some(px(0.).into());
        let mut under = div();
        under.style().flex_grow = Some(1. - crate::theme::metrics::EMPTY_PANE_TOP_SHARE);
        under.style().flex_shrink = Some(1.);
        under.style().flex_basis = Some(px(0.).into());
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .pt(px(m.empty_pane_top))
            .px(px(m.empty_pane_side))
            .flex()
            .flex_col()
            .items_center()
            .overflow_hidden()
            .child(above)
            .child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .max_w(px(m.tiles_width))
                    .flex()
                    .flex_col()
                    .child(tiles)
                    .child(below),
            )
            .child(under)
    }

    /// Up, Down and Enter on the recent files while the pane has the focus,
    /// in either skin.
    pub(super) fn recent_keys(p: usize, d: Div, cx: &Context<Self>) -> Div {
        let (up, down, enter) = (cx.entity(), cx.entity(), cx.entity());
        let (next, prev, click) = (cx.entity(), cx.entity(), cx.entity());
        d.key_context("EmptyPane")
            // A click in the empty pane gives it the keys (its tiles' Tab).
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                click.update(cx, |this, cx| {
                    if let Some(pane) = this.panes.get(p) {
                        if !pane.focus_handle.contains_focused(window, cx) {
                            pane.focus_handle.focus(window, cx);
                        }
                    }
                })
            })
            // Fleet's cycle (the keyboard probe, `v-empty-tabs`): the pane
            // itself (no ring), then the three tiles, around; the tree is
            // not in it.
            .on_action(move |_: &FocusNext, window, cx| {
                next.update(cx, |this, cx| this.step_empty_pane(p, true, window, cx))
            })
            .on_action(move |_: &FocusPrev, window, cx| {
                prev.update(cx, |this, cx| this.step_empty_pane(p, false, window, cx))
            })
            .on_action(move |_: &PopupUp, _, cx| {
                up.update(cx, |this, cx| this.step_recent(p, -1, cx))
            })
            .on_action(move |_: &PopupDown, _, cx| {
                down.update(cx, |this, cx| this.step_recent(p, 1, cx))
            })
            .on_action(move |_: &PopupConfirm, _, cx| {
                enter.update(cx, |this, cx| this.open_recent(p, cx))
            })
    }

    /// The tui welcome's recent files: under the chords, a blank row,
    /// `Recent Files` in `text_secondary`, then a row each (the name, two
    /// cells, the path cut in its middle in `text_tertiary`), the selected
    /// one filled with `list_bg_focused`, as the startup page's rows; a click
    /// opens one. `left`, `top`, `width` in cells; at most `max` rows.
    pub(super) fn render_tui_recent(
        &self,
        p: usize,
        (left, top, width, max): (usize, usize, usize, usize),
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let cell = crate::skin::Cell::current(cx);
        let rows = self.empty_pane_rows();
        let selected = self.panes[p]
            .recent_selected
            .min(rows.len().saturating_sub(1));
        let mut out = vec![div()
            .absolute()
            .left(cell.cols(left + 1))
            .top(cell.rows(top + 1))
            .h(px(cell.h))
            .whitespace_nowrap()
            .text_color(theme.text_secondary)
            .child("Recent Files")
            .into_any_element()];
        let entity = cx.entity();
        for (ix, path) in rows.into_iter().enumerate().take(max) {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let room = width.saturating_sub(crate::skin::Cell::text_cols(&name) + 4);
            let shown = fit_middle(&display_path(&path), room);
            let entity = entity.clone();
            out.push(
                div()
                    .id(ElementId::NamedInteger("tui-recent".into(), ix as u64))
                    .absolute()
                    .left(cell.cols(left))
                    .top(cell.rows(top + 2 + ix))
                    .w(cell.cols(width))
                    .h(px(cell.h))
                    .flex()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .cursor_pointer()
                    .when(ix == selected, |d| d.bg(theme.list_bg_focused))
                    .child(div().w(cell.cols(1)).flex_shrink_0())
                    .child(div().text_color(theme.text_primary).child(name))
                    .child(div().w(cell.cols(2)).flex_shrink_0())
                    .child(div().text_color(theme.text_tertiary).child(shown))
                    .on_click(move |_, _, cx| {
                        let open = path.clone();
                        entity.update(cx, |this, cx| {
                            this.active_pane = p;
                            this.panes[p].recent_selected = 0;
                            this.open_path(open, false, cx);
                            this.focus_active_editor(cx);
                        });
                    })
                    .into_any_element(),
            );
        }
        out
    }

    fn step_empty_pane(
        &mut self,
        p: usize,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.panes.get(p) else {
            return;
        };
        let mut stops = vec![pane.focus_handle.clone()];
        // The tui skin draws no tiles: its pane is the only stop.
        if crate::skin::Skin::current(cx) != crate::skin::Skin::Tui {
            stops.extend(pane.tile_focus.iter().cloned());
        }
        crate::focus_cycle::step(&stops, forward, window, cx);
        cx.notify();
    }

    fn step_recent(&mut self, p: usize, delta: isize, cx: &mut Context<Self>) {
        let len = self.empty_pane_rows().len();
        if let Some(pane) = self.panes.get_mut(p) {
            pane.recent_selected = step_selection(pane.recent_selected, delta, len);
            cx.notify();
        }
    }

    fn open_recent(&mut self, p: usize, cx: &mut Context<Self>) {
        let rows = self.empty_pane_rows();
        let Some(pane) = self.panes.get(p) else {
            return;
        };
        let Some(path) = rows.get(pane.recent_selected.min(rows.len().saturating_sub(1))) else {
            return;
        };
        self.active_pane = p;
        self.panes[p].recent_selected = 0;
        self.open_path(path.clone(), false, cx);
        self.focus_active_editor(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_rows_skip_missing_and_repeated_files() {
        let recent: Vec<PathBuf> = [
            "/a/one.rs",
            "/a/gone.rs",
            "/a/one.rs",
            "/a/two.rs",
            "/a/three.rs",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        let exists = |p: &Path| !p.ends_with("gone.rs");
        assert_eq!(
            recent_rows(&recent, exists, 10),
            vec![
                PathBuf::from("/a/one.rs"),
                PathBuf::from("/a/two.rs"),
                PathBuf::from("/a/three.rs")
            ]
        );
        assert_eq!(recent_rows(&recent, exists, 2).len(), 2);
        assert!(recent_rows(&[], exists, 10).is_empty());
    }

    #[test]
    fn a_path_is_fitted_in_its_middle() {
        assert_eq!(fit_middle("/a/b.rs", 10), "/a/b.rs");
        assert_eq!(fit_middle("/home/u/src/main.rs", 9), "/hom…n.rs");
        assert_eq!(fit_middle("/home/u/src/main.rs", 9).chars().count(), 9);
        assert_eq!(fit_middle("ñañaña", 4), "ña…a");
        assert_eq!(fit_middle("abc", 1), "…");
        assert_eq!(fit_middle("abc", 0), "");
    }

    #[test]
    fn the_selection_stops_at_either_end() {
        assert_eq!(step_selection(0, -1, 3), 0);
        assert_eq!(step_selection(0, 1, 3), 1);
        assert_eq!(step_selection(2, 1, 3), 2);
        // A selection past the rows (they shrank) comes back in first.
        assert_eq!(step_selection(5, -1, 3), 1);
        assert_eq!(step_selection(0, 1, 0), 0);
    }

    #[test]
    fn the_tiles_are_fleets() {
        let labels: Vec<&str> = EDITOR_TILES.iter().map(|(_, l)| *l).collect();
        assert_eq!(labels, ["Go To...", "Actions...", "New File..."]);
        for (id, _) in EDITOR_TILES {
            assert!(crate::keymap::action_for(id).is_some(), "{id}");
        }
    }
}
