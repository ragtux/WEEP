//! A panel's tab row with more tabs than fit (`docs/fleet-probe.md`, "A
//! panel's tab row too narrow for its tabs"): Fleet's row scrolls under
//! its `+`, which stays at the row's end; the wheel moves it, a tab that
//! becomes the active one (or is clicked) is brought into view, and a cut
//! end fades out. `tiling::RowScroll` decides all of it; this reads the
//! row as gpui laid it out and moves its scroll handle. Both skins' rows
//! use it (`render_panel_tabs`, `render_tui_panel`), the tui skin's in
//! whole cells.

use super::*;
use crate::tiling::{RowScroll, Slot};

impl Workspace {
    /// A half's tab row as last laid out, and how far it is scrolled.
    pub(super) fn tab_row_scroll(half: &Half) -> (RowScroll, f32) {
        row_scroll(&half.tab_scroll)
    }

    /// The active tab's place among the row's children: none during a
    /// drag, when the row shows a gap or lacks the dragged tab.
    pub(super) fn half_active_slot(&self, side: Side, h: usize) -> Option<usize> {
        let half = self.panel(side).halves.get(h)?;
        let row = self.half_row(side, h);
        if row.len() != half.tools.len() {
            return None;
        }
        row.iter()
            .position(|slot| matches!(slot, Slot::Tab { index, .. } if *index == half.active))
            .filter(|_| !row.contains(&Slot::Gap))
    }

    /// A wheel event over a half's tabs: `line` is what one line of the
    /// wheel moves them (a notch is three lines on Linux and Windows; a
    /// touchpad's pixels move them as they are).
    pub(super) fn tab_row_wheel(
        &mut self,
        side: Side,
        h: usize,
        event: &gpui::ScrollWheelEvent,
        line: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(half) = self.panel(side).halves.get(h) else {
            return;
        };
        let (row, at) = row_scroll(&half.tab_scroll);
        if row.max() <= 0. {
            return;
        }
        // The row has one axis: a vertical wheel moves it too.
        let to = match event.delta {
            gpui::ScrollDelta::Lines(lines) => {
                let turned = if lines.x != 0. { lines.x } else { lines.y };
                row.wheel(at, turned, line)
            }
            gpui::ScrollDelta::Pixels(by) => {
                let by = if by.x != px(0.) { by.x } else { by.y };
                row.wheel(at, f32::from(by), 1.)
            }
        };
        cx.stop_propagation();
        if to == at {
            return;
        }
        half.tab_scroll.set_offset(point(px(-to), px(0.)));
        // The row's scroll bar shows for a while after the wheel.
        half.tab_scrolled.set(Some(std::time::Instant::now()));
        let shown = std::time::Duration::from_millis(crate::theme::metrics::PANEL_TAB_BAR_MS);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(shown).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }

    /// Laid after the row's tabs: brings the active tab into view when it
    /// is not the one last shown (`pad` clear of the view's ends, `lead`
    /// the row's padding before its first tab) and, with `step`, keeps the
    /// scroll on whole cells. The tabs are the scrolling element's only
    /// children, in the row's order. A scroll it changes shows a frame
    /// later, when `view` (the workspace) draws the row's ends again.
    pub(super) fn tab_row_follow(
        view: EntityId,
        half: &Half,
        active_slot: Option<usize>,
        pad: f32,
        lead: f32,
        step: Option<f32>,
    ) -> impl IntoElement {
        let handle = half.tab_scroll.clone();
        let revealed = half.tab_revealed.clone();
        let active = half.tools.get(half.active).copied();
        canvas(
            move |_, window, _| {
                let (row, at) = row_scroll(&handle);
                let mut to = row.clamp(at);
                if revealed.get() != active {
                    let first = handle.bounds_for_item(0);
                    let tab = active_slot.and_then(|slot| handle.bounds_for_item(slot));
                    if let (Some(first), Some(tab)) = (first, tab) {
                        let start = f32::from(tab.left() - first.left()) + lead;
                        to = row.reveal(to, start, start + f32::from(tab.size.width), pad);
                        revealed.set(active);
                    }
                }
                if let Some(step) = step {
                    to = row.snapped(to, step);
                }
                if (to - at).abs() > 0.01 {
                    handle.set_offset(point(px(-to), px(0.)));
                    window.on_next_frame(move |_, cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
    }
}

/// The row behind `handle` as gpui last laid it out, and its scroll.
fn row_scroll(handle: &ScrollHandle) -> (RowScroll, f32) {
    let view = f32::from(handle.bounds().size.width);
    let row = RowScroll {
        view,
        content: view + f32::from(handle.max_offset().x),
    };
    (row, -f32::from(handle.offset().x))
}
