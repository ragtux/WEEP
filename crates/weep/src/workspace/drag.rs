//! Dragging tabs, as Fleet 1.48 does it (`docs/fleet-probe.md`, "Tab
//! dragging and splits"). One drag for an editor's tab and a panel's tool
//! tab alike: a press becomes a drag 6 px from where it was; the tab then
//! becomes its row's active one and leaves the row, where a gap of its
//! width opens and follows the pointer; over a split's body or a panel the
//! zone under the pointer is filled and the target framed; the release
//! moves the tab there (into the row at the gap, among the target's tabs,
//! or into a new split or panel half on that side), and Escape changes
//! nothing. A release outside the window opens a file's tab in a window of
//! its own (`drag_released_out`). A tool dropped on a split becomes an
//! editor tab, an editor tab dropped on a panel a panel tab; the outer band
//! of the editor area beside a closed panel opens that panel for the drag.
//!
//! gpui carries the drag (its ghost follows the pointer, its release ends
//! it); every decision is `tiling.rs`'s, from what was laid out last frame.
//! Nothing moves in the workspace until the drop, and no island moves on
//! screen either: what the drag shows meanwhile (the row without the tab,
//! a split left blank by its only tab) is drawn from `DragState`, so a
//! cancel is forgetting it.

use super::*;
use crate::tiling::{self, Edge, Rect, Slot, Target, Zone};

/// The value gpui carries while a tab is dragged; what is dragged and
/// where it would land is the workspace's `DragState`.
pub(super) struct TabDrag;

/// The gap between two editor splits being dragged (the split's path in the tree).
pub(super) struct SplitDrag {
    pub path: Vec<bool>,
}

/// The gap between a panel's halves being dragged.
pub(super) struct HalfDrag {
    pub side: Side,
}

/// What is dragged: an editor's tab by its identity, or a panel's tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Dragged {
    Tab(EntityId),
    Tool(ToolTab),
}

pub(super) struct DragState {
    what: Dragged,
    /// Where the button went down.
    press: Point<Pixels>,
    /// The pointer has gone the threshold: the drag shows.
    started: bool,
    /// The dragged tab's width: the gap's.
    width: Pixels,
    target: Option<Target>,
    pointer: Point<Pixels>,
    /// The tab its row showed before the dragged one became active: the
    /// row shows it again while the dragged tab is out of the row.
    previous: Option<Dragged>,
    /// The closed panel this drag opened, and the band that asked for it.
    band: Option<(Side, Rect)>,
    ghost: Entity<TabGhost>,
    /// Where the pointer holds the dragged tab, from its top-left corner,
    /// and the tab's height: the ghost keeps both.
    grab: Point<Pixels>,
    height: Pixels,
    /// The tab row the ghost lies on (`tiling::ghost_row`).
    lock: Option<tiling::RowId>,
}

/// What the ghost covers in the tab row it lies on, painted under it
/// blurred: Fleet's ghost lies over a blur of what it covers
/// (`drag_ghost::smudge`). Over a split's body or a panel WEEP shows
/// nothing of what it covers.
#[derive(Default)]
pub(super) struct Frost {
    /// The pointer's offset in the tab when gpui began the drag: gpui puts
    /// the ghost's view at the pointer less it.
    offset: Point<Pixels>,
    /// The dragged tab's width.
    width: Pixels,
    /// The row the ghost lies on: its slots as laid out this frame, and
    /// what each of its tabs shows by its index in the row less the
    /// dragged tab.
    row: Option<(Slots, Vec<Covered>)>,
}

/// A tab of the row under the ghost, as the row shows it.
#[derive(Clone)]
struct Covered {
    title: SharedString,
    icon: Option<&'static str>,
    tool: bool,
    selected: bool,
}

impl Frost {
    /// The covered tabs, blurred, placed as they lie under the ghost whose
    /// ring is `shift` from where gpui puts the view; none off a tab row.
    /// Clipped to the ghost.
    pub(super) fn layer(
        &self,
        shift: Point<Pixels>,
        window: &Window,
        theme: &Theme,
        m: &Metrics,
    ) -> Option<gpui::AnyElement> {
        let (slots, tabs) = self.row.as_ref()?;
        let ring = px(m.editor_tab_drag_ring);
        let reach = px(3. * m.ghost_frost_sigma) + ring;
        // The ghost's tab corner (inside the ring), in the window.
        let corner = window.mouse_position() - self.offset + shift + point(ring, ring);
        let (left, right) = (corner.x - reach, corner.x + self.width + reach);
        let slots = slots.borrow();
        let placed = slots
            .iter()
            .filter(|(_, b)| b.size.width > px(0.) && b.right() > left && b.origin.x < right)
            .filter_map(|(closed, b)| Some((*b, tabs.get((*closed)?)?)))
            .map(|(b, tab)| covered_tab(tab, b, corner, theme, m))
            .collect::<Vec<_>>();
        if placed.is_empty() {
            return None;
        }
        let frost = div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .children(placed);
        Some(frost.into_any_element())
    }
}

/// A covered tab where it lies (`b`), from the ghost's tab `corner`, as the
/// blur shows it: its fill, its icon a soft spot, its name a soft bar
/// (`drag_ghost::smudge`); the close cross, faint and small, is left out.
fn covered_tab(
    tab: &Covered,
    b: Bounds<Pixels>,
    corner: Point<Pixels>,
    theme: &Theme,
    m: &Metrics,
) -> gpui::AnyElement {
    use crate::drag_ghost::smudge;
    use crate::theme::metrics::GHOST_FROST_INK;
    let (sigma, inset) = (m.ghost_frost_sigma, m.ghost_frost_inset);
    let text = if tab.selected {
        theme.tab_text_selected
    } else {
        theme.tab_text
    };
    let body = div()
        .absolute()
        .left(b.origin.x - corner.x)
        .top(b.origin.y - corner.y)
        .w(b.size.width)
        .h(b.size.height)
        .flex()
        .items_center()
        .when(tab.selected, |d| {
            d.shadow(vec![smudge(theme.tab_bg_selected, sigma, 0.)])
        })
        .text_color(gpui::transparent_black());
    // The name, laid out as the row lays it, painting only its blur.
    let label = |bold: bool| {
        div()
            .whitespace_nowrap()
            .when(bold, |d| d.font_weight(FontWeight::SEMIBOLD))
            .shadow(vec![smudge(text.opacity(GHOST_FROST_INK), sigma, inset)])
            .child(tab.title.clone())
    };
    if tab.tool {
        return body
            .px(px(m.panel_tab_pad_x))
            .child(label(tab.selected))
            .into_any_element();
    }
    body.pl(px(m.editor_tab_pad_left))
        .when(tab.icon.is_some(), |d| {
            let spot = smudge(theme.icon_secondary.opacity(GHOST_FROST_INK), sigma, inset);
            d.child(
                div()
                    .size(px(m.icon_size))
                    .flex_shrink_0()
                    .mr(px(m.editor_tab_icon_gap))
                    .shadow(vec![spot]),
            )
        })
        .child(label(tab.selected))
        .into_any_element()
}

/// A file's tab on its way to a window of its own.
pub(super) struct TornTab {
    path: PathBuf,
    /// The document's text, when it is unsaved.
    text: Option<String>,
    caret: usize,
}

/// Where a dragged tab is now.
#[derive(Clone, Copy)]
enum Place {
    Pane(usize, usize),
    Half(Side, usize, usize),
}

/// A tab taken out of its place, on its way to another.
enum Carried {
    Tab(Tab),
    Tool(ToolTab),
}

fn rect(b: Bounds<Pixels>) -> Rect {
    Rect::new(
        f32::from(b.origin.x),
        f32::from(b.origin.y),
        f32::from(b.size.width),
        f32::from(b.size.height),
    )
}

fn bounds(r: Rect) -> Bounds<Pixels> {
    Bounds::new(point(px(r.x), px(r.y)), gpui::size(px(r.w), px(r.h)))
}

/// Records where slot `k` of a tab row is laid out.
pub(super) fn slot_canvas(slots: &Slots, k: usize) -> impl IntoElement {
    let slots = slots.clone();
    canvas(
        move |bounds, _, _| {
            if let Some(slot) = slots.borrow_mut().get_mut(k) {
                slot.1 = bounds;
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Records where an island (or a region) is laid out; its parent is `relative`.
pub(super) fn bounds_canvas(cell: &Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    let cell = cell.clone();
    canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

fn strip(slots: &Slots, spacing: f32) -> tiling::Strip {
    let slots = slots.borrow();
    let shown = || slots.iter().filter(|(_, b)| b.size.width > px(0.));
    tiling::Strip {
        start: shown().next().map_or(0., |(_, b)| f32::from(b.origin.x)),
        tabs: shown()
            .filter_map(|(ix, b)| Some(((*ix)?, f32::from(b.size.width))))
            .collect(),
        spacing,
    }
}

impl Workspace {
    // ---- what a drag shows ------------------------------------------------------

    fn dragging(&self) -> Option<&DragState> {
        self.drag.as_ref().filter(|d| d.started)
    }

    fn dragged_place(&self, what: Dragged) -> Option<Place> {
        match what {
            Dragged::Tab(id) => self.tab_place(id).map(|(p, ix)| Place::Pane(p, ix)),
            Dragged::Tool(tab) => Side::ALL.into_iter().find_map(|side| {
                let halves = self.panel(side).halves.iter().enumerate();
                let mut places = halves.filter_map(|(h, half)| {
                    Some(Place::Half(
                        side,
                        h,
                        half.tools.iter().position(|t| *t == tab)?,
                    ))
                });
                places.next()
            }),
        }
    }

    /// Split `p`'s row now, and its slots made ready for this frame.
    pub(super) fn pane_row(&self, p: usize) -> Vec<Slot> {
        let pane = &self.panes[p];
        let (dragged, gap) = match self.dragging() {
            Some(drag) => (
                match drag.what {
                    Dragged::Tab(id) => pane.tabs.iter().position(|t| t.id() == id),
                    Dragged::Tool(_) => None,
                },
                match drag.target {
                    Some(Target::PaneRow { pane: id, index }) if id == pane.id => Some(index),
                    _ => None,
                },
            ),
            None => (None, None),
        };
        Self::row(&pane.slots, pane.tabs.len(), dragged, gap)
    }

    /// The tab row of a panel's half now.
    pub(super) fn half_row(&self, side: Side, h: usize) -> Vec<Slot> {
        let half = &self.panel(side).halves[h];
        let (dragged, gap) = match self.dragging() {
            Some(drag) => (
                match drag.what {
                    Dragged::Tool(tab) => half.tools.iter().position(|t| *t == tab),
                    Dragged::Tab(_) => None,
                },
                match drag.target {
                    Some(Target::HalfRow {
                        side: s,
                        half: id,
                        index,
                    }) if s == side && id == half.id => Some(index),
                    _ => None,
                },
            ),
            None => (None, None),
        };
        Self::row(&half.slots, half.tools.len(), dragged, gap)
    }

    fn row(slots: &Slots, len: usize, dragged: Option<usize>, gap: Option<usize>) -> Vec<Slot> {
        let row = tiling::row_shown(len, dragged, gap);
        *slots.borrow_mut() = row
            .iter()
            .map(|slot| match slot {
                Slot::Tab { closed, .. } => (Some(*closed), Bounds::default()),
                Slot::Gap => (None, Bounds::default()),
            })
            .collect();
        row
    }

    /// The live gap: the dragged tab's width, empty.
    pub(super) fn render_gap(
        &self,
        slots: &Slots,
        slot: usize,
        height: Pixels,
    ) -> gpui::AnyElement {
        let width = self.drag.as_ref().map_or(px(0.), |d| d.width);
        div()
            .w(width)
            .h(height)
            .flex_shrink_0()
            .relative()
            .child(slot_canvas(slots, slot))
            .into_any_element()
    }

    /// The split a drag has emptied: its only tab is the dragged one and
    /// is out of its row. Fleet keeps the split where it is until the
    /// release (the whole layout holds while a tab is dragged), blank, and
    /// offers it whole; `closeEmptySplit` closes it at the drop.
    pub(super) fn drag_emptied_pane(&self) -> Option<usize> {
        let drag = self.dragging()?;
        let Some(Place::Pane(p, _)) = self.dragged_place(drag.what) else {
            return None;
        };
        let pane = &self.panes[p];
        let in_row = matches!(drag.target, Some(Target::PaneRow { pane: id, .. }) if id == pane.id);
        (pane.tabs.len() == 1 && !in_row).then_some(p)
    }

    /// The island a drag would leave empty, as a drop target: the split or
    /// panel half whose only tab is the dragged one.
    fn drag_alone(&self) -> Option<tiling::RowId> {
        let drag = self.dragging()?;
        match self.dragged_place(drag.what)? {
            Place::Pane(p, _) => {
                let pane = &self.panes[p];
                (pane.tabs.len() == 1).then_some(tiling::RowId::Pane(pane.id))
            }
            Place::Half(side, h, _) => {
                let half = &self.panel(side).halves[h];
                (half.tools.len() == 1).then_some(tiling::RowId::Half(side, half.id))
            }
        }
    }

    /// The islands and their tab rows as last laid out.
    fn drag_geometry(&self, cx: &App) -> (Vec<tiling::PaneGeometry>, Vec<tiling::HalfGeometry>) {
        let m = cx.global::<Metrics>();
        let tui = (crate::skin::Skin::current(cx) == crate::skin::Skin::Tui)
            .then(|| crate::skin::Cell::current(cx));
        let show_tabs = Self::settings(cx).editor_show_tabs()
            && !Self::settings(cx).editor_distraction_free_mode();
        let pane_row = match (show_tabs, tui) {
            (false, _) => 0.,
            (true, Some(cell)) => cell.h,
            (true, None) => m.editor_tab_bar_height,
        };
        let half_row = match tui {
            Some(cell) => cell.h,
            None => m.panel_header_pad_top + m.panel_tab_height + m.panel_header_pad_bottom,
        };
        let (tab_spacing, tool_spacing) = match tui {
            Some(_) => (0., 0.),
            None => (m.editor_tab_gap, m.panel_tab_gap + m.panel_tab_margin_right),
        };
        let panes = self
            .splits
            .leaves()
            .into_iter()
            .filter_map(|id| self.pane_index(id))
            .map(|p| {
                let pane = &self.panes[p];
                tiling::PaneGeometry {
                    id: pane.id,
                    rect: rect(pane.bounds.get()),
                    row: pane_row,
                    strip: strip(&pane.slots, tab_spacing),
                }
            })
            .collect();
        let mut halves = Vec::new();
        for side in Side::ALL {
            let panel = self.panel(side);
            if !panel.open {
                continue;
            }
            for half in &panel.halves {
                halves.push(tiling::HalfGeometry {
                    side,
                    id: half.id,
                    rect: rect(half.bounds.get()),
                    row: if half.tools.is_empty() { 0. } else { half_row },
                    strip: strip(&half.slots, tool_spacing),
                    split: panel.halves.len() == 2,
                });
            }
        }
        (panes, halves)
    }

    // ---- the drag ---------------------------------------------------------------

    /// gpui began a drag on a tab (2 px from the press); it shows nothing
    /// until the pointer has gone Fleet's 6.
    pub(super) fn drag_pressed(
        &mut self,
        what: Dragged,
        width: Option<Pixels>,
        at: Point<Pixels>,
        ghost: Entity<TabGhost>,
        cx: &mut Context<Self>,
    ) {
        let m = *cx.global::<Metrics>();
        let press = self.tab_press.take().unwrap_or(at);
        // gpui paints the ghost at the pointer less its offset in the tab
        // now; Fleet's tab keeps the offset the press had, the ring outside it.
        let ring = px(m.editor_tab_drag_ring);
        let shift = point(at.x - press.x - ring, at.y - press.y - ring);
        let tab = self
            .dragged_place(what)
            .and_then(|place| self.slot_bounds(place));
        let corner = tab.map_or(press, |b| b.origin);
        let height = tab.map_or(px(m.editor_tab_height), |b| b.size.height);
        ghost.update(cx, |ghost, _| {
            ghost.shift = shift;
            ghost.frost = Frost {
                offset: at - corner,
                width: width.unwrap_or(px(0.)),
                row: None,
            };
        });
        self.drag = Some(DragState {
            what,
            press,
            started: false,
            width: width.unwrap_or(px(0.)),
            target: None,
            pointer: at,
            previous: None,
            band: None,
            ghost,
            grab: press - corner,
            height,
            lock: None,
        });
    }

    /// Where a tab in `place` was laid out last frame (no drag showing:
    /// its slot is its index).
    fn slot_bounds(&self, place: Place) -> Option<Bounds<Pixels>> {
        let (slots, ix) = match place {
            Place::Pane(p, ix) => (&self.panes[p].slots, ix),
            Place::Half(side, h, ix) => (&self.panel(side).halves[h].slots, ix),
        };
        let slots = slots.borrow();
        let found = slots.iter().find(|(closed, _)| *closed == Some(ix))?;
        Some(found.1).filter(|b| b.size.width > px(0.))
    }

    /// The tab rows as last laid out, each with the line its tabs lie on.
    fn ghost_rows(&self, cx: &App) -> Vec<tiling::GhostRow> {
        let (panes, halves) = self.drag_geometry(cx);
        let height = self.drag.as_ref().map_or(0., |d| f32::from(d.height));
        let row = |id, area: Rect, slots: &Slots| {
            let slots = slots.borrow();
            let line = slots.iter().find(|(_, b)| b.size.height > px(0.));
            let (top, h) = match line {
                Some((_, b)) => (f32::from(b.origin.y), f32::from(b.size.height)),
                None => (area.y + (area.h - height) / 2., height),
            };
            tiling::GhostRow {
                id,
                area,
                top,
                height: h,
            }
        };
        let mut rows = Vec::new();
        for pane in panes.iter().filter(|p| p.row > 0.) {
            if let Some(p) = self.pane_index(pane.id) {
                let area = Rect::new(pane.rect.x, pane.rect.y, pane.rect.w, pane.row);
                rows.push(row(
                    tiling::RowId::Pane(pane.id),
                    area,
                    &self.panes[p].slots,
                ));
            }
        }
        for half in halves.iter().filter(|h| h.row > 0.) {
            let halves = &self.panel(half.side).halves;
            if let Some(found) = halves.iter().find(|h| h.id == half.id) {
                let area = Rect::new(half.rect.x, half.rect.y, half.rect.w, half.row);
                let id = tiling::RowId::Half(half.side, half.id);
                rows.push(row(id, area, &found.slots));
            }
        }
        rows
    }

    /// What the tabs of row `id` show, by their index in the row less the
    /// dragged tab, and the row's slots.
    fn covered_row(&self, id: tiling::RowId, cx: &App) -> Option<(Slots, Vec<Covered>)> {
        let what = self.drag.as_ref()?.what;
        match id {
            tiling::RowId::Pane(pane) => {
                let pane = &self.panes[self.pane_index(pane)?];
                let tabs = pane.tabs.iter().enumerate();
                let covered = tabs
                    .filter(|(_, t)| what != Dragged::Tab(t.id()))
                    .map(|(ix, t)| Covered {
                        title: t.title(cx).into(),
                        icon: t.icon(cx),
                        tool: false,
                        selected: pane.active == Some(ix),
                    })
                    .collect();
                Some((pane.slots.clone(), covered))
            }
            tiling::RowId::Half(side, half) => {
                let halves = &self.panel(side).halves;
                let half = halves.iter().find(|h| h.id == half)?;
                let tools = half.tools.iter().enumerate();
                let covered = tools
                    .filter(|(_, t)| what != Dragged::Tool(**t))
                    .map(|(ix, t)| Covered {
                        title: self.tool_tab_label(*t, cx),
                        icon: None,
                        tool: true,
                        selected: half.active == ix,
                    })
                    .collect();
                Some((half.slots.clone(), covered))
            }
        }
    }

    /// The ghost keeps to the tab row the pointer is in, moving only along
    /// it, and follows the pointer freely off the rows (Fleet's: "its row
    /// is the tab's own until the pointer leaves it"); on a row it shows
    /// the row's tabs it covers through it.
    fn place_ghost(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            return;
        }
        let m = *cx.global::<Metrics>();
        let rows = self.ghost_rows(cx);
        let Some(drag) = self.dragging() else {
            return;
        };
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let lock = tiling::ghost_row(&rows, drag.lock, x, y, m.ghost_row_slack);
        let row = rows.iter().find(|r| Some(r.id) == lock);
        let grab = (f32::from(drag.grab.x), f32::from(drag.grab.y));
        let (gx, gy) = tiling::ghost_origin(x, y, grab, f32::from(drag.height), row);
        let ghost = drag.ghost.clone();
        let covered = lock.and_then(|id| self.covered_row(id, cx));
        if let Some(drag) = self.drag.as_mut() {
            drag.lock = lock;
        }
        let ring = px(m.editor_tab_drag_ring);
        ghost.update(cx, |ghost, cx| {
            // From where gpui puts the view to the ring's corner.
            let view = at - ghost.frost.offset;
            ghost.shift = point(px(gx) - ring - view.x, px(gy) - ring - view.y);
            ghost.frost.row = covered;
            cx.notify();
        });
    }

    pub(super) fn drag_moved(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = *cx.global::<Metrics>();
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let from = drag.pointer;
        drag.pointer = at;
        if !drag.started {
            let press = (f32::from(drag.press.x), f32::from(drag.press.y));
            let now = (f32::from(at.x), f32::from(at.y));
            if !tiling::drag_begins(press, now, m.drag_threshold) {
                return;
            }
            drag.started = true;
            drag.ghost.update(cx, |ghost, cx| {
                ghost.shown = true;
                cx.notify();
            });
            // The dragged tab becomes its row's active one at once.
            let what = drag.what;
            let previous = self.shown_beside(what);
            if let Some(drag) = self.drag.as_mut() {
                drag.previous = previous;
            }
            self.activate_dragged(what, window, cx);
            self.retarget_soon(window, cx);
        }
        self.drag_band(at, window, cx);
        self.retarget(from, at, cx);
        self.show_dragged_row(None, cx);
        self.place_ghost(at, cx);
        cx.notify();
    }

    /// The tab the dragged tab's row shows now, unless it is the dragged
    /// one itself.
    fn shown_beside(&self, what: Dragged) -> Option<Dragged> {
        let shown = match self.dragged_place(what)? {
            Place::Pane(p, _) => Dragged::Tab(self.panes[p].active_tab()?.id()),
            Place::Half(side, h, _) => {
                let half = &self.panel(side).halves[h];
                Dragged::Tool(*half.tools.get(half.active)?)
            }
        };
        (shown != what).then_some(shown)
    }

    /// While the dragged tab is in its own row, the row shows it; out of
    /// the row (over a body, a panel, another row) its split or panel
    /// shows what it will when the tab is gone: the tab shown before, else
    /// its neighbour. `back` says so outright (a cancel puts it back).
    fn show_dragged_row(&mut self, back: Option<bool>, cx: &mut Context<Self>) {
        let Some(drag) = self.dragging() else {
            return;
        };
        let (what, previous, target) = (drag.what, drag.previous, drag.target);
        let ghost = drag.ghost.clone();
        let Some(place) = self.dragged_place(what) else {
            return;
        };
        let in_row = back.unwrap_or(match (place, target) {
            (Place::Pane(p, _), Some(Target::PaneRow { pane, .. })) => self.panes[p].id == pane,
            (Place::Half(side, h, _), Some(Target::HalfRow { side: s, half, .. })) => {
                s == side && self.panel(side).halves[h].id == half
            }
            _ => false,
        });
        // The ghost is the tab as its row shows it: selected in its row,
        // plain out of it; over a filled zone the fill tints it too.
        let tinted = matches!(target, Some(Target::Pane { .. } | Target::Half { .. }));
        ghost.update(cx, |ghost, cx| {
            if (ghost.selected, ghost.tinted) != (in_row, tinted) {
                (ghost.selected, ghost.tinted) = (in_row, tinted);
                cx.notify();
            }
        });
        // The neighbour a closed tab leaves active: the next, else the one before.
        let beside = |ix: usize, len: usize| {
            if ix + 1 < len {
                ix + 1
            } else {
                ix.saturating_sub(1)
            }
        };
        match place {
            Place::Pane(p, ix) => {
                let before = previous.and_then(|prev| match self.dragged_place(prev) {
                    Some(Place::Pane(q, at)) if q == p => Some(at),
                    _ => None,
                });
                let pane = &mut self.panes[p];
                let other = before.unwrap_or(beside(ix, pane.tabs.len()));
                let shown = Some(if in_row { ix } else { other });
                if pane.active != shown {
                    pane.active = shown;
                    // The tab the split shows has the keyboard focus, as
                    // after the drop.
                    if let Some(tab) = pane.active_tab() {
                        let handle = tab.focus_handle(cx);
                        self.focus_later(handle, cx);
                    }
                }
            }
            Place::Half(side, h, ix) => {
                let before = previous.and_then(|prev| match self.dragged_place(prev) {
                    Some(Place::Half(s, g, at)) if s == side && g == h => Some(at),
                    _ => None,
                });
                let half = &mut self.panel_mut(side).halves[h];
                let other = before.unwrap_or(beside(ix, half.tools.len()));
                half.active = if in_row { ix } else { other };
            }
        }
    }

    fn activate_dragged(&mut self, what: Dragged, window: &mut Window, cx: &mut Context<Self>) {
        match self.dragged_place(what) {
            Some(Place::Pane(p, ix)) => {
                self.active_pane = p;
                self.panes[p].active = Some(ix);
                self.focus_editor_now(window, cx);
                self.after_activate(cx);
            }
            Some(Place::Half(side, h, ix)) => self.select_tool_tab(side, h, ix, window, cx),
            None => {}
        }
    }

    /// The target under the pointer, come from `from`: in the row it was
    /// in the gap follows it (`tiling::follow`).
    fn retarget(&mut self, from: Point<Pixels>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let (panes, halves) = self.drag_geometry(cx);
        let entered = tiling::target(&panes, &halves, f32::from(at.x), f32::from(at.y));
        let entered = tiling::whole(entered, self.drag_alone());
        let strip = match entered {
            Some(Target::PaneRow { pane, .. }) => {
                panes.iter().find(|p| p.id == pane).map(|p| &p.strip)
            }
            Some(Target::HalfRow { half, .. }) => {
                halves.iter().find(|h| h.id == half).map(|h| &h.strip)
            }
            _ => None,
        };
        if let Some(drag) = self.drag.as_mut() {
            let (from, to) = (f32::from(from.x), f32::from(at.x));
            let width = f32::from(drag.width);
            drag.target = tiling::follow(drag.target, entered, strip, width, from, to);
        }
    }

    /// The layout has changed under a still pointer (the drag began, a
    /// panel opened or closed): the target is taken again once it is laid out.
    fn retarget_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |this, window, cx| {
                if let Some(at) = this.dragging().map(|d| d.pointer) {
                    let _ = window;
                    this.retarget(at, at, cx);
                    this.show_dragged_row(None, cx);
                    this.place_ghost(at, cx);
                    cx.notify();
                }
            });
            cx.notify();
        });
    }

    /// The outer band of the editor area beside a closed panel opens that
    /// panel as a target; it closes again when the pointer leaves it.
    fn drag_band(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let Some(drag) = self.drag.as_ref() else {
            return;
        };
        if let Some((side, band)) = drag.band {
            if band.contains(x, y) || rect(self.panel(side).bounds.get()).contains(x, y) {
                return;
            }
            self.panel_mut(side).open = false;
            if let Some(drag) = self.drag.as_mut() {
                drag.band = None;
            }
            self.retarget_soon(window, cx);
        }
        let closed = [
            !self.panels[0].open,
            !self.panels[1].open,
            !self.panels[2].open,
        ];
        let area = rect(self.editor_area.get());
        // Over a tab row the row wins: its ends lie in the left and right
        // bands, a low split's in the bottom one.
        let (panes, halves) = self.drag_geometry(cx);
        let rows: Vec<Rect> = panes
            .iter()
            .map(|p| Rect::new(p.rect.x, p.rect.y, p.rect.w, p.row))
            .chain(
                halves
                    .iter()
                    .map(|h| Rect::new(h.rect.x, h.rect.y, h.rect.w, h.row)),
            )
            .collect();
        if let Some((side, band)) = tiling::band(area, closed, &rows, x, y) {
            self.panel_mut(side).open = true;
            if let Some(drag) = self.drag.as_mut() {
                drag.band = Some((side, band));
            }
            self.retarget_soon(window, cx);
        }
    }

    /// The drag is over: a panel it opened stays open when the pointer is
    /// still over it (`keep`), else it closes again.
    fn end_band(&mut self, drag: &DragState, keep: bool) {
        let Some((side, band)) = drag.band else {
            return;
        };
        let (x, y) = (f32::from(drag.pointer.x), f32::from(drag.pointer.y));
        let over = band.contains(x, y) || rect(self.panel(side).bounds.get()).contains(x, y);
        if !(keep && over) {
            self.panel_mut(side).open = false;
        }
        self.save_layout();
    }

    /// Escape, or a release outside the window: the tab is back in its
    /// place, still its row's active one.
    pub(super) fn drag_cancel(&mut self, escape: bool, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        // The tab is its row's active one again.
        self.drag = Some(drag);
        self.show_dragged_row(Some(true), cx);
        let Some(drag) = self.drag.take() else {
            return;
        };
        if let Some(Place::Pane(p, ix)) = self.dragged_place(drag.what).filter(|_| drag.started) {
            let handle = self.panes[p].tabs[ix].focus_handle(cx);
            self.focus_later(handle, cx);
        }
        // Escape leaves the pointer where it is, and a panel under it
        // open; a release outside the window has no panel under it.
        self.end_band(&drag, escape);
        self.tab_press = None;
        cx.notify();
    }

    pub(super) fn drag_dropped(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.tab_press = None;
        if !drag.started {
            // A press that wandered under the threshold is a click.
            self.activate_dragged(drag.what, window, cx);
            cx.notify();
            return;
        }
        self.end_band(&drag, true);
        let (what, target) = (drag.what, drag.target);
        let moved = target.is_some_and(|target| self.drop_on(what, target, window, cx));
        if !moved {
            // Dropped on nothing, or where it was: it stays, and stays
            // its row's active tab.
            self.drag = Some(drag);
            self.show_dragged_row(Some(true), cx);
            self.drag = None;
            self.activate_dragged(what, window, cx);
        }
        self.save_layout();
        cx.notify();
    }

    /// gpui dropped the drag and nothing was hit: the button came up
    /// outside the window (`at`: where, in the window's coordinates). A
    /// file's tab opens in a window of its own there, on the same
    /// workspace, and leaves this one (Fleet's, by the user's word;
    /// `docs/fleet-probe.md`, "A tab dragged out of the window"); any
    /// other tab, a tool's or Settings', is back in its place as before.
    pub(super) fn drag_released_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = window.mouse_position();
        let torn = self.dragging().and_then(|drag| {
            let Dragged::Tab(id) = drag.what else {
                return None;
            };
            let view = window.viewport_size();
            let size = (f32::from(view.width), f32::from(view.height));
            if !tiling::released_outside(size, f32::from(at.x), f32::from(at.y)) {
                return None;
            }
            self.torn_tab(id, &[id], cx)?;
            Some((id, Self::torn_bounds(at, window, cx)))
        });
        self.drag_cancel(false, cx);
        let Some((id, (bounds, display))) = torn else {
            return;
        };
        self.tabs_to_window(vec![id], Some(id), bounds, display, false, cx);
    }

    /// `weep/move-tab-into-new-window`: every file tab of the active split
    /// in a window of its own, in their order, the active one active
    /// there, as tabs torn off and let go at the pointer. They leave this
    /// window; the split's other tabs (Settings, a tool) stay.
    pub(super) fn move_tab_into_new_window(
        &mut self,
        _: &MoveTabIntoNewWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pane_to_window(false, window, cx);
    }

    /// `weep/copy-tab-into-new-window`: the same, the tabs staying here
    /// too. The new window reads the files and follows this one's saves,
    /// as a torn tab whose file another tab still shows here does.
    pub(super) fn copy_tab_into_new_window(
        &mut self,
        _: &CopyTabIntoNewWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pane_to_window(true, window, cx);
    }

    /// The active split's tabs that show a file a new window can open, in
    /// their order (the tab row's menu greys the two rows when none does).
    pub(super) fn pane_movable_tabs(&self, cx: &mut Context<Self>) -> Vec<EntityId> {
        let Some(pane) = self.panes.get(self.active_pane) else {
            return Vec::new();
        };
        let ids: Vec<EntityId> = pane.tabs.iter().map(Tab::id).collect();
        ids.iter()
            .copied()
            .filter(|id| self.torn_tab(*id, &ids, cx).is_some())
            .collect()
    }

    fn pane_to_window(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.pane_movable_tabs(cx);
        if ids.is_empty() {
            return;
        }
        let pane = &self.panes[self.active_pane];
        let active = pane.active_tab().map(Tab::id).filter(|id| ids.contains(id));
        let (bounds, display) = Self::torn_bounds(window.mouse_position(), window, cx);
        self.tabs_to_window(ids, active, bounds, display, keep, cx);
    }

    /// Opens the files of tabs `ids` in a new window on this workspace at
    /// `bounds`, in that order, `active`'s file the active tab there, each
    /// caret (and, when they move, the unsaved text) with them. Unless
    /// `keep`, each tab leaves this window once its file shows there.
    fn tabs_to_window(
        &mut self,
        ids: Vec<EntityId>,
        active: Option<EntityId>,
        bounds: Bounds<Pixels>,
        display: Option<gpui::DisplayId>,
        keep: bool,
        cx: &mut Context<Self>,
    ) {
        // After this frame: the new window's workspace is made outside
        // this one's update. A tab leaves only once it shows there.
        let (this, root) = (cx.weak_entity(), self.root.clone());
        cx.defer(move |cx| {
            let Some(this) = this.upgrade() else {
                return;
            };
            // One tab a file there: a file two of these tabs show goes once,
            // and both leave with it.
            let mut torn: Vec<(Vec<EntityId>, TornTab)> = Vec::new();
            let mut active_path = None;
            this.update(cx, |this, cx| {
                for &id in &ids {
                    let Some(mut tab) = this.torn_tab(id, &ids, cx) else {
                        continue;
                    };
                    if Some(id) == active {
                        active_path = Some(tab.path.clone());
                    }
                    if let Some((same, _)) = torn.iter_mut().find(|(_, t)| t.path == tab.path) {
                        same.push(id);
                        continue;
                    }
                    if keep {
                        // The text stays with the tab here.
                        tab.text = None;
                    }
                    torn.push((vec![id], tab));
                }
            });
            if torn.is_empty() {
                return;
            }
            let open = torn.iter().map(|(_, t)| t.path.clone()).collect();
            let (groups, tabs): (Vec<_>, Vec<_>) = torn.into_iter().unzip();
            let landed = Rc::new(std::cell::RefCell::new(Vec::new()));
            let then = {
                let landed = landed.clone();
                move |new: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                    for tab in tabs {
                        landed.borrow_mut().push(new.land_torn(tab, cx));
                    }
                    let place = active_path.and_then(|path| new.find_tab(&path, cx));
                    if let Some((p, ix)) = place {
                        new.activate_tab(p, ix, window, cx);
                    }
                }
            };
            // The tabs leave this window once the new one took them: gpui
            // opens it on the executor's next turn, and `then` runs there.
            let after = move |_, cx: &mut App| {
                if keep {
                    return;
                }
                let gone: Vec<EntityId> = groups
                    .into_iter()
                    .zip(landed.borrow().iter())
                    .filter(|(_, landed)| **landed)
                    .flat_map(|(ids, _)| ids)
                    .collect();
                if !gone.is_empty() {
                    this.update(cx, |this, cx| this.tabs_torn_off(&gone, cx));
                }
            };
            crate::open_workspace_window_at(root, open, false, bounds, display, then, after, cx);
        });
    }

    /// What a tab takes to a window of its own: its file, its text when
    /// that is unsaved, its caret. `None` for a tab that stays: one that
    /// shows no file, or a file the new window could not read again (gone
    /// from the disk, too big), whose unsaved text would be lost.
    /// `going`: the tabs leaving together with it.
    fn torn_tab(
        &self,
        id: EntityId,
        going: &[EntityId],
        cx: &mut Context<Self>,
    ) -> Option<TornTab> {
        let (p, ix) = self.tab_place(id)?;
        let editor = self.panes[p].tabs[ix].editor()?.clone();
        let path = editor.read(cx).path(cx)?;
        let document = editor.read(cx).document.clone();
        let document = document.read(cx);
        if document.is_gone() || document.too_big().is_some() || !path.is_file() {
            return None;
        }
        // Unsaved text goes with the document's last tabs here; while
        // another tab shows it, it stays here with that one (the new
        // window reads the file, and follows this window's save).
        let staying = self.tabs_showing_except(&editor.read(cx).document, going, cx);
        let alone = staying == 0;
        let text = (alone && document.is_dirty()).then(|| document.buffer.text());
        let caret = editor.update(cx, |editor, cx| editor.caret(cx));
        Some(TornTab { path, text, caret })
    }

    /// The tabs of this window that show `document`.
    fn tabs_showing(&self, document: &Entity<Document>, cx: &App) -> usize {
        self.tabs_showing_except(document, &[], cx)
    }

    /// The tabs of this window but `except` that show `document`.
    fn tabs_showing_except(
        &self,
        document: &Entity<Document>,
        except: &[EntityId],
        cx: &App,
    ) -> usize {
        self.every_tab()
            .filter(|tab| !except.contains(&tab.id()))
            .filter_map(|tab| tab.editor())
            .filter(|editor| editor.read(cx).document == *document)
            .count()
    }

    /// Where the torn tab's window opens: this window's size, its corner
    /// at the pointer (`tiling::torn_window`).
    fn torn_bounds(
        at: Point<Pixels>,
        window: &Window,
        cx: &App,
    ) -> (Bounds<Pixels>, Option<gpui::DisplayId>) {
        // A maximized or full-screen window hands on the size it had before.
        let size = match window.window_bounds() {
            gpui::WindowBounds::Windowed(b)
            | gpui::WindowBounds::Maximized(b)
            | gpui::WindowBounds::Fullscreen(b) => b.size,
        };
        let size = (f32::from(size.width), f32::from(size.height));
        let pointer = (f32::from(at.x), f32::from(at.y));
        let new = tiling::torn_window(rect(window.bounds()), pointer, size);
        // macOS counts a window's place from its display's corner: the
        // new one is asked for on this window's display.
        (bounds(new), window.display(cx).map(|d| d.id()))
    }

    /// In the new window: the torn tab's file is open (the window opened
    /// with it); its unsaved text and its caret are put back. Says whether
    /// the tab is there.
    fn land_torn(&mut self, torn: TornTab, cx: &mut Context<Self>) -> bool {
        let Some((p, ix)) = self.find_tab(&torn.path, cx) else {
            return false;
        };
        let Some(editor) = self.panes[p].tabs[ix].editor().cloned() else {
            return false;
        };
        if let Some(text) = &torn.text {
            let document = editor.read(cx).document.clone();
            document.update(cx, |document, cx| {
                document.edit(cx, |buffer| buffer.set_text(text));
            });
        }
        editor.update(cx, |editor, cx| {
            editor.select_range(torn.caret..torn.caret, cx);
        });
        true
    }

    /// The torn tabs show in their own window: they leave this one, asking
    /// nothing (their unsaved text went with them). A window whose last
    /// tab left closes, as Fleet's does.
    fn tabs_torn_off(&mut self, ids: &[EntityId], cx: &mut Context<Self>) {
        for &id in ids {
            let Some((p, ix)) = self.tab_place(id) else {
                continue;
            };
            let document = self.panes[p].tabs[ix]
                .editor()
                .map(|editor| editor.read(cx).document.clone());
            self.remove_tab(p, ix, cx);
            // Its unsaved text went with it: the document is not kept for it
            // here, where auto save would write it under the new window's.
            if let Some(document) = document.filter(|d| self.tabs_showing(d, cx) == 0) {
                if self.documents.contains(&document) {
                    self.documents.retain(|d| *d != document);
                    if let Some(path) = document.read(cx).path.clone() {
                        self.smart_document_closed(&path);
                    }
                }
            }
        }
        if tiling::torn_closes(self.every_tab().count()) {
            // As the close button: what else the window holds is asked about.
            self.close_window_command(cx);
            return;
        }
        let handle = self.active_focus_handle(cx);
        self.focus_later(handle, cx);
        self.after_activate(cx);
        self.save_layout();
        cx.notify();
    }

    /// Escape cancels a drag. A bound key never reaches an element's key
    /// listener (the editor binds Escape), so the hook is the interceptor
    /// that runs before the bindings, as `watch_shortcuts`'s.
    pub(super) fn watch_drag_escape(&mut self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            if event.keystroke.key != "escape" {
                return;
            }
            let handle = window.window_handle();
            let cancelled = weak.update(cx, |this, cx| {
                let dragging = this.drag.is_some() && this.window == handle;
                if dragging {
                    this.drag_cancel(true, cx);
                }
                dragging
            });
            if cancelled.unwrap_or(false) {
                cx.stop_active_drag(window);
                cx.stop_propagation();
            }
        })
        .detach();
    }

    // ---- the drop ---------------------------------------------------------------

    fn drop_on(
        &mut self,
        what: Dragged,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(from) = self.dragged_place(what) else {
            return false;
        };
        // On its own island's body: the centre changes nothing, and a tab
        // alone in its split has nothing to split from.
        match (from, target) {
            (Place::Pane(p, _), Target::Pane { pane, zone })
                if self.panes[p].id == pane
                    && (zone == Zone::Centre || self.panes[p].tabs.len() == 1) =>
            {
                return false;
            }
            (
                Place::Half(side, h, _),
                Target::Half {
                    side: s,
                    half,
                    zone: Zone::Centre,
                },
            ) if s == side && self.panel(side).halves[h].id == half => return false,
            _ => {}
        }
        let carried = self.take_tab(from, cx);
        let edge = |zone: Zone| match zone {
            Zone::Centre => None,
            Zone::Edge(edge) => Some(edge),
        };
        match target {
            Target::PaneRow { pane, index } => {
                self.land_in_pane(carried, pane, None, Some(index), window, cx)
            }
            Target::Pane { pane, zone } => {
                self.land_in_pane(carried, pane, edge(zone), None, window, cx)
            }
            Target::HalfRow { side, half, index } => {
                self.land_in_half(carried, side, half, None, Some(index), window, cx)
            }
            Target::Half { side, half, zone } => {
                self.land_in_half(carried, side, half, edge(zone), None, window, cx)
            }
        }
        true
    }

    /// Takes the tab out of its place. A split it leaves empty closes
    /// (`closeEmptySplit`); so does a panel's half, and the panel is whole.
    fn take_tab(&mut self, from: Place, cx: &mut Context<Self>) -> Carried {
        match from {
            Place::Pane(p, ix) => {
                let pane = &mut self.panes[p];
                let tab = pane.tabs.remove(ix);
                pane.active = match pane.active {
                    _ if pane.tabs.is_empty() => None,
                    Some(a) if a > ix => Some(a - 1),
                    Some(a) => Some(a.min(pane.tabs.len() - 1)),
                    None => Some(0),
                };
                if pane.tabs.is_empty()
                    && self.panes.len() > 1
                    && Self::settings(cx).close_empty_split()
                {
                    self.remove_pane(p);
                }
                Carried::Tab(tab)
            }
            Place::Half(side, h, ix) => {
                let panel = self.panel_mut(side);
                let half = &mut panel.halves[h];
                let tab = half.tools.remove(ix);
                if half.active > ix || half.active >= half.tools.len() {
                    half.active = half.active.saturating_sub(1);
                }
                if half.tools.is_empty() {
                    panel.close_half(h);
                }
                Carried::Tool(tab)
            }
        }
    }

    /// What was carried as an editor tab: a tool becomes a tab that shows
    /// the tool's own view; an editor tab back from a panel is itself again.
    fn as_tab(&mut self, carried: Carried, cx: &mut Context<Self>) -> Tab {
        let tool = match carried {
            Carried::Tab(tab) => return tab,
            Carried::Tool(tool) => tool,
        };
        if tool.tool == Tool::Docked {
            if let Some(ix) = self.docked.iter().position(|(id, _)| *id == tool.instance) {
                return self.docked.remove(ix).1;
            }
        }
        let (focus, own_focus) = match self.tool_focus(tool, cx) {
            Some(focus) => (focus, false),
            None => (cx.focus_handle(), true),
        };
        Tab {
            view: TabView::Tool(HostedTool {
                tab: tool,
                key: cx.new(|_| EmptyView),
                focus,
                own_focus,
                title: self.tool_tab_label(tool, cx),
            }),
            preview: false,
        }
    }

    /// What was carried as a panel tab: a tool back from the editor is the
    /// tool again; an editor tab is docked, its panel tab naming it.
    fn as_tool(&mut self, carried: Carried) -> ToolTab {
        match carried {
            Carried::Tool(tool) => tool,
            Carried::Tab(Tab {
                view: TabView::Tool(hosted),
                ..
            }) => hosted.tab,
            Carried::Tab(mut tab) => {
                tab.preview = false;
                let instance = self.next_docked;
                self.next_docked += 1;
                self.docked.push((instance, tab));
                ToolTab {
                    tool: Tool::Docked,
                    instance,
                }
            }
        }
    }

    /// The tab lands in split `pane`: at `index` of its row, at the row's
    /// end, or (`edge`) in a new split on that side of it. It is the active
    /// tab there and has the keyboard focus.
    fn land_in_pane(
        &mut self,
        carried: Carried,
        pane: usize,
        edge: Option<Edge>,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.as_tab(carried, cx);
        let mut p = self
            .pane_index(pane)
            .unwrap_or(self.active_pane.min(self.panes.len() - 1));
        if let Some(edge) = edge {
            p = self.insert_pane(p, edge, cx);
        }
        let pane = &mut self.panes[p];
        let ix = tiling::insert_index(index, pane.tabs.len());
        pane.tabs.insert(ix, tab);
        pane.active = Some(ix);
        pane.scroll.scroll_to_item(ix);
        self.active_pane = p;
        self.focus_editor_now(window, cx);
        self.after_activate(cx);
    }

    /// The tab lands in a panel's half: at `index` of its row, at the
    /// row's end, or (`edge`) in a new half on that side. A panel already
    /// in halves is not split again: the tab joins the half.
    #[allow(clippy::too_many_arguments)]
    fn land_in_half(
        &mut self,
        carried: Carried,
        side: Side,
        half: usize,
        edge: Option<Edge>,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tool = self.as_tool(carried);
        let new = Half::new(Vec::new(), cx);
        let panel = self.panel_mut(side);
        panel.open = true;
        let mut h = panel
            .half_index(half)
            .unwrap_or(panel.current.min(panel.halves.len() - 1));
        if let (Some(edge), 1) = (edge, panel.halves.len()) {
            h = if edge.first() { 0 } else { 1 };
            panel.halves.insert(h, new);
            panel.ratio = 0.5;
        }
        panel.current = h;
        let half = &mut panel.halves[h];
        let ix = tiling::insert_index(index, half.tools.len());
        half.tools.insert(ix, tool);
        half.active = ix;
        self.focus_tool_tab(side, ix, window, cx);
    }

    // ---- panels' halves, docked tabs ----------------------------------------------

    pub(super) fn select_tool_tab(
        &mut self,
        side: Side,
        h: usize,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.panel_mut(side);
        if h >= panel.halves.len() || ix >= panel.halves[h].tools.len() {
            return;
        }
        panel.current = h;
        panel.active = ix;
        // A clicked tab cut off by the row's end comes into view.
        panel.halves[h].tab_revealed.set(None);
        self.focus_tool_tab(side, ix, window, cx);
        cx.notify();
    }

    /// An empty half's `×`: the half closes and the panel is whole again.
    pub(super) fn close_half(
        &mut self,
        side: Side,
        h: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.panel_mut(side);
        if panel.halves.len() != 2 || h >= 2 || !panel.halves[h].tools.is_empty() {
            return;
        }
        let had_focus = panel.halves[h].focus_handle.contains_focused(window, cx);
        panel.close_half(h);
        if had_focus {
            let active = self.panel(side).active;
            self.focus_tool_tab(side, active, window, cx);
        }
        cx.notify();
    }

    pub(super) fn docked_tab(&self, instance: usize) -> Option<&Tab> {
        self.docked
            .iter()
            .find(|(id, _)| *id == instance)
            .map(|(_, tab)| tab)
    }

    /// Every tab that shows something of the editor's: the splits', then
    /// those dropped on panels.
    pub(super) fn every_tab(&self) -> impl Iterator<Item = &Tab> {
        let docked = self.docked.iter().map(|(_, tab)| tab);
        self.panes.iter().flat_map(|p| &p.tabs).chain(docked)
    }

    /// The panel tab of a docked editor tab, by the tab's identity.
    pub(super) fn docked_place(&self, id: EntityId) -> Option<(Side, usize, usize)> {
        let (instance, _) = self.docked.iter().find(|(_, tab)| tab.id() == id)?;
        let tab = ToolTab {
            tool: Tool::Docked,
            instance: *instance,
        };
        match self.dragged_place(Dragged::Tool(tab))? {
            Place::Half(side, h, ix) => Some((side, h, ix)),
            Place::Pane(..) => None,
        }
    }

    /// Shows a docked editor tab in its panel, with the keyboard focus.
    pub(super) fn reveal_docked(&mut self, id: EntityId, cx: &mut Context<Self>) -> bool {
        let Some((side, h, ix)) = self.docked_place(id) else {
            return false;
        };
        let panel = self.panel_mut(side);
        panel.open = true;
        panel.current = h;
        panel.active = ix;
        if let Some(tab) = self.every_tab().find(|tab| tab.id() == id) {
            let handle = tab.focus_handle(cx);
            self.focus_later(handle, cx);
        }
        self.chooser = None;
        self.save_layout();
        cx.notify();
        true
    }

    /// Closes a docked editor tab, asking nothing (`close_tabs` asked).
    pub(super) fn remove_docked(&mut self, id: EntityId, cx: &mut Context<Self>) -> bool {
        let Some((side, h, ix)) = self.docked_place(id) else {
            return false;
        };
        let half = &mut self.panel_mut(side).halves[h];
        let tab = half.tools.remove(ix);
        if half.active > ix || half.active >= half.tools.len() {
            half.active = half.active.saturating_sub(1);
        }
        if let Some(at) = self.docked.iter().position(|(i, _)| *i == tab.instance) {
            let (_, tab) = self.docked.remove(at);
            if let Some(path) = tab.path(cx) {
                self.closed.push(path);
            }
        }
        self.prune_documents(cx);
        cx.notify();
        true
    }

    /// A tool among the editor's tabs, where it is.
    pub(super) fn hosted_tool(&self, matches: impl Fn(&ToolTab) -> bool) -> Option<(usize, usize)> {
        self.panes.iter().enumerate().find_map(|(p, pane)| {
            let ix = pane.tabs.iter().position(|tab| match &tab.view {
                TabView::Tool(hosted) => matches(&hosted.tab),
                _ => false,
            })?;
            Some((p, ix))
        })
    }

    /// Before each frame: a panel's half holding the focus is its current
    /// one, a docked editor tab holding it is the active tab, and the tools
    /// among the editor's tabs carry their current names.
    pub(super) fn sync_islands(&mut self, window: &Window, cx: &App) {
        for panel in &mut self.panels {
            let focused = panel
                .halves
                .iter()
                .position(|h| h.focus_handle.contains_focused(window, cx));
            if let Some(h) = focused {
                panel.current = h;
            }
            panel.current = panel.current.min(panel.halves.len() - 1);
        }
        self.docked_active = self
            .docked
            .iter()
            .find(|(_, tab)| tab.focus_handle(cx).contains_focused(window, cx))
            .map(|(id, _)| *id);
        let mut titles = Vec::new();
        for (p, pane) in self.panes.iter().enumerate() {
            for (ix, tab) in pane.tabs.iter().enumerate() {
                if let TabView::Tool(hosted) = &tab.view {
                    titles.push((p, ix, self.tool_tab_label(hosted.tab, cx)));
                }
            }
        }
        for (p, ix, title) in titles {
            if let TabView::Tool(hosted) = &mut self.panes[p].tabs[ix].view {
                hosted.title = title;
            }
        }
    }

    // ---- the gaps between islands -------------------------------------------------

    /// The gap between two splits dragged: it follows the pointer, each
    /// part keeping its minimum.
    pub(super) fn split_gap_moved(
        &mut self,
        path: &[bool],
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let m = *cx.global::<Metrics>();
        let area = rect(self.editor_area.get());
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            // On the grid: the region and the pointer in cells.
            let cell = crate::skin::Cell::current(cx);
            let cells = Rect::new(0., 0., area.w / cell.w, area.h / cell.h);
            let at = ((x - area.x) / cell.w, (y - area.y) / cell.h);
            self.splits
                .drag_splitter(path, cells, 1., at, TUI_SPLIT_MIN, true);
        } else {
            self.splits
                .drag_splitter(path, area, m.island_margin, (x, y), m.split_min, false);
        }
        cx.notify();
    }

    /// The gap between a panel's halves dragged: each half keeps its
    /// minimum, and neither collapses.
    pub(super) fn half_gap_moved(&mut self, side: Side, at: Point<Pixels>, cx: &mut Context<Self>) {
        let m = *cx.global::<Metrics>();
        let area = rect(self.panel(side).bounds.get());
        let (extent, pointer) = match side {
            Side::Bottom => (area.w, f32::from(at.x) - area.x),
            Side::Left | Side::Right => (area.h, f32::from(at.y) - area.y),
        };
        let (gap, min) = if crate::skin::Skin::current(cx) == crate::skin::Skin::Tui {
            let cell = crate::skin::Cell::current(cx);
            let pitch = if side == Side::Bottom { cell.w } else { cell.h };
            (pitch, TUI_SPLIT_MIN * pitch)
        } else {
            (m.island_margin, m.panel_half_min)
        };
        self.panel_mut(side).ratio = tiling::half_ratio(extent, gap, pointer, min);
        cx.notify();
    }

    // ---- the drop target's fill and frame -------------------------------------------

    /// Over a split's body or a panel: the zone under the pointer filled
    /// with `dragAndDrop.background` (the half on that side, or the whole),
    /// and the target in a 1 px frame of `dragAndDrop.border.default`, 1 px
    /// outside the island, brightening towards the pointer to
    /// `dragAndDrop.border.highlight`. In the tui skin the fill is the
    /// zone's cells in `drag_bg` and the island's frame turns
    /// `drag_border_highlight`.
    pub(super) fn render_drop_overlay(
        &self,
        theme: &Theme,
        m: &Metrics,
        cx: &App,
    ) -> Option<gpui::AnyElement> {
        let drag = self.dragging()?;
        let (island, zone) = match drag.target? {
            Target::Pane { pane, zone } => (self.panes[self.pane_index(pane)?].bounds.get(), zone),
            Target::Half { side, half, zone } => {
                let panel = self.panel(side);
                (panel.halves[panel.half_index(half)?].bounds.get(), zone)
            }
            Target::PaneRow { .. } | Target::HalfRow { .. } => return None,
        };
        let island = rect(island);
        let tui = (crate::skin::Skin::current(cx) == crate::skin::Skin::Tui)
            .then(|| crate::skin::Cell::current(cx));
        let mut fill = tiling::zone_fill(island, zone);
        if let Some(cell) = tui {
            // Whole cells: an odd island's half ends on the nearest column (row).
            let snap = |v: f32, from: f32, pitch: f32| from + ((v - from) / pitch).round() * pitch;
            let (x, y) = (
                snap(fill.x, island.x, cell.w),
                snap(fill.y, island.y, cell.h),
            );
            let right = snap(fill.right(), island.x, cell.w);
            let bottom = snap(fill.bottom(), island.y, cell.h);
            fill = Rect::new(x, y, right - x, bottom - y);
        }
        let fill = bounds(fill);
        let fill_color = theme.drag_bg;
        let (line, highlight) = (theme.drag_border, theme.drag_border_highlight);
        let m = *m;
        let pointer = (f32::from(drag.pointer.x), f32::from(drag.pointer.y));
        let paint = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.paint_quad(gpui::fill(fill, fill_color));
                if let Some(cell) = tui {
                    let cols = (island.w / cell.w).round() as usize;
                    let rows = (island.h / cell.h).round() as usize;
                    let origin = point(px(island.x), px(island.y));
                    crate::skin::paint_frame(window, origin, cell, cols, rows, &[], highlight, &m);
                    return;
                }
                let frame = island.outset(m.drop_frame_gap + m.drop_frame);
                let radius = px(m.island_radius + m.drop_frame_gap + m.drop_frame);
                let ring = |color: gpui::Hsla| {
                    gpui::quad(
                        bounds(frame),
                        radius,
                        gpui::transparent_black(),
                        px(m.drop_frame),
                        color,
                        gpui::BorderStyle::Solid,
                    )
                };
                window.paint_quad(ring(line));
                // The highlight: the same ring again through short windows
                // along it, each as bright as it is near the pointer.
                let step = 4. * m.zoom;
                let band = f32::from(radius);
                let mut piece = |x: f32, y: f32, w: f32, h: f32, at: (f32, f32)| {
                    let (dx, dy) = (at.0 - pointer.0, at.1 - pointer.1);
                    let t = tiling::frame_highlight((dx * dx + dy * dy).sqrt(), island);
                    if t > 0. {
                        let mask = gpui::ContentMask {
                            bounds: bounds(Rect::new(x, y, w, h)),
                        };
                        window.with_content_mask(Some(mask), |window| {
                            window.paint_quad(ring(highlight.opacity(t)));
                        });
                    }
                };
                // The top and bottom runs carry the corners.
                let mut x = frame.x;
                while x < frame.right() {
                    let w = step.min(frame.right() - x);
                    let mid = x + w / 2.;
                    piece(x, frame.y, w, band, (mid, frame.y));
                    piece(x, frame.bottom() - band, w, band, (mid, frame.bottom()));
                    x += step;
                }
                let mut y = frame.y + band;
                while y < frame.bottom() - band {
                    let h = step.min(frame.bottom() - band - y);
                    let mid = y + h / 2.;
                    piece(frame.x, y, band, h, (frame.x, mid));
                    piece(frame.right() - band, y, band, h, (frame.right(), mid));
                    y += step;
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        Some(paint.into_any_element())
    }
}

/// The fewest cells a split or a panel's half keeps in the tui skin.
const TUI_SPLIT_MIN: f32 = 4.;
