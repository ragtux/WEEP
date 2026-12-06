//! Fleet's tiling as plain functions (`docs/fleet-probe.md`, "Tab dragging
//! and splits"): the editor region's split tree (both directions, nested
//! without limit), the drop zones of a split and of a panel, the live gap
//! in a tab row, the band beside a closed panel, the panels' halves (a left
//! or right panel splits once into a top and a bottom half, the bottom
//! panel once into a left and a right half). No gpui here: the workspace
//! draws what these decide (`workspace/drag.rs`).

use crate::theme::metrics::{
    DROP_FRAME_CORE, DROP_FRAME_REACH, DROP_ZONE_X, DROP_ZONE_Y, PANEL_BAND, PANEL_DROP_ZONE,
};
use crate::workspace::Side;

/// A rectangle in logical px (or in whole cells, in the tui skin).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// The rectangle grown by `d` on every side.
    pub fn outset(&self, d: f32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2. * d, self.h + 2. * d)
    }

    /// The half on `edge`'s side: what a drop on that zone fills.
    pub fn half(&self, edge: Edge) -> Rect {
        match edge {
            Edge::Left => Rect::new(self.x, self.y, self.w / 2., self.h),
            Edge::Right => Rect::new(self.x + self.w / 2., self.y, self.w / 2., self.h),
            Edge::Top => Rect::new(self.x, self.y, self.w, self.h / 2.),
            Edge::Bottom => Rect::new(self.x, self.y + self.h / 2., self.w, self.h / 2.),
        }
    }
}

/// How a split lays its two parts: side by side, or one above the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub fn axis(self) -> Axis {
        match self {
            Edge::Left | Edge::Right => Axis::Row,
            Edge::Top | Edge::Bottom => Axis::Column,
        }
    }

    /// The new part comes first (left or top).
    pub fn first(self) -> bool {
        matches!(self, Edge::Left | Edge::Top)
    }
}

/// Where on a split or a panel the pointer is: the centre joins its tabs,
/// an edge makes a new split (or half) on that side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Centre,
    Edge(Edge),
}

/// A press becomes a drag once the pointer is `threshold` px from it.
pub fn drag_begins(press: (f32, f32), at: (f32, f32), threshold: f32) -> bool {
    let (dx, dy) = (at.0 - press.0, at.1 - press.1);
    (dx * dx + dy * dy).sqrt() >= threshold
}

/// The zone of an editor split under the pointer: the outer 20 % of its
/// width are left and right, the outer 25 % of its height top and bottom,
/// the rest the centre. In a corner the side zones win (not measured).
pub fn editor_zone(r: Rect, x: f32, y: f32) -> Zone {
    if x < r.x + r.w * DROP_ZONE_X {
        Zone::Edge(Edge::Left)
    } else if x >= r.right() - r.w * DROP_ZONE_X {
        Zone::Edge(Edge::Right)
    } else if y < r.y + r.h * DROP_ZONE_Y {
        Zone::Edge(Edge::Top)
    } else if y >= r.bottom() - r.h * DROP_ZONE_Y {
        Zone::Edge(Edge::Bottom)
    } else {
        Zone::Centre
    }
}

/// The zone of a panel under the pointer. A whole left or right panel has
/// a top and a bottom zone, the bottom panel a left and a right one; a panel
/// already in halves offers the half under the pointer whole (a second
/// split is refused).
pub fn panel_zone(side: Side, split: bool, r: Rect, x: f32, y: f32) -> Zone {
    if split {
        return Zone::Centre;
    }
    match side {
        Side::Left | Side::Right => {
            if y < r.y + r.h * PANEL_DROP_ZONE {
                Zone::Edge(Edge::Top)
            } else if y >= r.bottom() - r.h * PANEL_DROP_ZONE {
                Zone::Edge(Edge::Bottom)
            } else {
                Zone::Centre
            }
        }
        Side::Bottom => {
            if x < r.x + r.w * PANEL_DROP_ZONE {
                Zone::Edge(Edge::Left)
            } else if x >= r.right() - r.w * PANEL_DROP_ZONE {
                Zone::Edge(Edge::Right)
            } else {
                Zone::Centre
            }
        }
    }
}

/// What a zone fills: the half on its side, or the whole for the centre.
pub fn zone_fill(r: Rect, zone: Zone) -> Rect {
    match zone {
        Zone::Centre => r,
        Zone::Edge(edge) => r.half(edge),
    }
}

/// The closed panel the pointer asks for: it is in the outer 10 % of the
/// editor area on that panel's side (`closed` by `Side::index`). Over a tab
/// row (`rows`: every split's and panel half's, as laid out) there is none:
/// the row's reorder wins, so a row's either end and a low split's row stay
/// rows (WEEP's choice; Fleet's was not measured).
pub fn band(area: Rect, closed: [bool; 3], rows: &[Rect], x: f32, y: f32) -> Option<(Side, Rect)> {
    if !area.contains(x, y) || rows.iter().any(|r| r.contains(x, y)) {
        return None;
    }
    let (bw, bh) = (area.w * PANEL_BAND, area.h * PANEL_BAND);
    let bands = [
        (Side::Left, Rect::new(area.x, area.y, bw, area.h)),
        (
            Side::Bottom,
            Rect::new(area.x, area.bottom() - bh, area.w, bh),
        ),
        (
            Side::Right,
            Rect::new(area.right() - bw, area.y, bw, area.h),
        ),
    ];
    bands
        .into_iter()
        .find(|(side, r)| closed[side.index()] && r.contains(x, y))
}

/// A tab row as laid out, without the dragged tab: where it starts, and
/// each shown tab's index (in the row without the dragged one) and width.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strip {
    pub start: f32,
    pub tabs: Vec<(usize, f32)>,
    /// The space between two tabs.
    pub spacing: f32,
}

impl Strip {
    /// Where the gap opens when the pointer comes into the row at `x`:
    /// after the tabs whose centre it has passed. At the start of a drag
    /// the row is still laid out with the dragged tab in it, and its own
    /// centre counts: a press right of the tab's middle opens the gap one
    /// tab further right (Fleet's does: main.rs pressed at 430 and dragged
    /// to 436 put config.json before the gap).
    pub fn enter(&self, x: f32) -> usize {
        let mut left = self.start;
        let mut index = 0;
        for (ix, width) in &self.tabs {
            if x < left + width / 2. {
                return *ix;
            }
            index = ix + 1;
            left += width + self.spacing;
        }
        index
    }

    /// The gap, at `gap` and `gap_width` wide, as the pointer goes from
    /// `from` to `to` in the row: it moves past a neighbour when the
    /// pointer crosses that neighbour's centre, the neighbour taken where
    /// it lies now (a tab after the gap lies the gap's width further
    /// right). So a gap that has moved does not move back until the pointer
    /// is back over the centre of the tab it passed, now on the other side.
    pub fn cross(&self, gap: usize, gap_width: f32, from: f32, to: f32) -> usize {
        // The tabs before the gap, by position.
        let mut k = self.tabs.iter().filter(|(ix, _)| *ix < gap).count();
        let left_of = |k: usize| {
            let before = self.tabs[..k].iter();
            self.start + before.map(|(_, w)| w + self.spacing).sum::<f32>()
        };
        while k < self.tabs.len() {
            let centre = left_of(k) + gap_width + self.spacing + self.tabs[k].1 / 2.;
            if !(from < centre && centre <= to) {
                break;
            }
            k += 1;
        }
        while k > 0 {
            let centre = left_of(k - 1) + self.tabs[k - 1].1 / 2.;
            if !(to <= centre && centre < from) {
                break;
            }
            k -= 1;
        }
        match self.tabs.get(k) {
            Some((ix, _)) => *ix,
            None => self.tabs.last().map_or(0, |(ix, _)| ix + 1),
        }
    }
}

/// What a tab row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The tab at `index` of the row; `closed` is its index in the row
    /// less the dragged tab.
    Tab { index: usize, closed: usize },
    /// The live gap, where the dragged tab would land.
    Gap,
}

/// A row of `len` tabs during a drag: the dragged tab (when it is one of
/// this row's) has left it, the others close up, and the gap opens at
/// `gap`, an index in the row less the dragged tab.
pub fn row_shown(len: usize, dragged: Option<usize>, gap: Option<usize>) -> Vec<Slot> {
    let mut out = Vec::with_capacity(len + 1);
    let mut closed = 0;
    for index in 0..len {
        if dragged == Some(index) {
            continue;
        }
        if gap == Some(closed) {
            out.push(Slot::Gap);
        }
        out.push(Slot::Tab { index, closed });
        closed += 1;
    }
    if gap.is_some_and(|g| g >= closed) {
        out.push(Slot::Gap);
    }
    out
}

/// Where a tab dropped at `gap` (an index in the row less the dragged tab)
/// lands among the `len` tabs the row then holds.
pub fn insert_index(gap: Option<usize>, len: usize) -> usize {
    gap.unwrap_or(len).min(len)
}

/// An editor split as laid out: its island, its tab row's height (none
/// when the tabs are hidden) and the row's tabs.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneGeometry {
    pub id: usize,
    pub rect: Rect,
    pub row: f32,
    pub strip: Strip,
}

/// A panel's half (or the whole panel) as laid out.
#[derive(Clone, Debug, PartialEq)]
pub struct HalfGeometry {
    pub side: Side,
    pub id: usize,
    pub rect: Rect,
    pub row: f32,
    pub strip: Strip,
    /// The panel is in halves.
    pub split: bool,
}

/// Where a dragged tab would land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// In an editor split's tab row, at the gap.
    PaneRow { pane: usize, index: usize },
    /// On an editor split's body.
    Pane { pane: usize, zone: Zone },
    /// In a panel half's tab row, at the gap.
    HalfRow {
        side: Side,
        half: usize,
        index: usize,
    },
    /// On a panel half's body.
    Half { side: Side, half: usize, zone: Zone },
}

/// The target as the pointer goes from `from` to `to` (x): in the row it
/// was in already the gap follows the pointer from where it was
/// ([`Strip::cross`]); anywhere else the target is the one entered.
pub fn follow(
    before: Option<Target>,
    entered: Option<Target>,
    strip: Option<&Strip>,
    gap_width: f32,
    from: f32,
    to: f32,
) -> Option<Target> {
    match (before, entered, strip) {
        (
            Some(Target::PaneRow { pane: a, index }),
            Some(Target::PaneRow { pane: b, .. }),
            Some(strip),
        ) if a == b => Some(Target::PaneRow {
            pane: a,
            index: strip.cross(index, gap_width, from, to),
        }),
        (
            Some(Target::HalfRow {
                side: sa,
                half: a,
                index,
            }),
            Some(Target::HalfRow {
                side: sb, half: b, ..
            }),
            Some(strip),
        ) if a == b && sa == sb => Some(Target::HalfRow {
            side: sa,
            half: a,
            index: strip.cross(index, gap_width, from, to),
        }),
        _ => entered,
    }
}

/// The drop target under the pointer, panels before splits.
pub fn target(panes: &[PaneGeometry], halves: &[HalfGeometry], x: f32, y: f32) -> Option<Target> {
    if let Some(h) = halves.iter().find(|h| h.rect.contains(x, y)) {
        if y < h.rect.y + h.row {
            return Some(Target::HalfRow {
                side: h.side,
                half: h.id,
                index: h.strip.enter(x),
            });
        }
        return Some(Target::Half {
            side: h.side,
            half: h.id,
            zone: panel_zone(h.side, h.split, h.rect, x, y),
        });
    }
    let p = panes.iter().find(|p| p.rect.contains(x, y))?;
    if y < p.rect.y + p.row {
        return Some(Target::PaneRow {
            pane: p.id,
            index: p.strip.enter(x),
        });
    }
    Some(Target::Pane {
        pane: p.id,
        zone: editor_zone(p.rect, x, y),
    })
}

/// How much of `dragAndDrop.border.highlight` the frame round `island`
/// shows at a point `distance` from the pointer: all of it within a tenth
/// of the reach, then less in a straight line down to none at the reach,
/// 0.6 of the island's shorter side.
pub fn frame_highlight(distance: f32, island: Rect) -> f32 {
    let reach = (DROP_FRAME_REACH * island.w.min(island.h)).max(1.);
    let core = DROP_FRAME_CORE * reach;
    (1. - (distance - core) / (reach - core)).clamp(0., 1.)
}

// ---- the panels' halves -------------------------------------------------------

/// A panel's two halves in `r`, `gap` apart: top and bottom for a side
/// panel, left and right for the bottom panel. `whole` keeps whole cells.
pub fn half_rects(side: Side, r: Rect, ratio: f32, gap: f32, whole: bool) -> [Rect; 2] {
    let axis = match side {
        Side::Bottom => Axis::Row,
        Side::Left | Side::Right => Axis::Column,
    };
    divide(r, axis, ratio, gap, whole)
}

/// The share of the first half when the gap is dragged to `pointer` (along
/// the panel's split axis), each half keeping `min`. A panel too small for
/// two minimums is halved.
pub fn half_ratio(extent: f32, gap: f32, pointer: f32, min: f32) -> f32 {
    let room = extent - gap;
    if room <= 2. * min || room <= 0. {
        return 0.5;
    }
    ((pointer - gap / 2.).clamp(min, room - min)) / room
}

fn divide(r: Rect, axis: Axis, ratio: f32, gap: f32, whole: bool) -> [Rect; 2] {
    let extent = match axis {
        Axis::Row => r.w,
        Axis::Column => r.h,
    };
    let room = (extent - gap).max(0.);
    let mut first = room * ratio;
    if whole {
        first = first.round().clamp(1f32.min(room), (room - 1.).max(0.));
    }
    let second = room - first;
    match axis {
        Axis::Row => [
            Rect::new(r.x, r.y, first, r.h),
            Rect::new(r.x + first + gap, r.y, second, r.h),
        ],
        Axis::Column => [
            Rect::new(r.x, r.y, r.w, first),
            Rect::new(r.x, r.y + first + gap, r.w, second),
        ],
    }
}

// ---- the editor region's split tree ------------------------------------------

/// The least extent along `axis` at which every split in `node` keeps
/// `min` along it, its nested splits holding their ratios: parts side by
/// side along the axis add up (with the gap), parts across it take the
/// larger. In whole cells the least is found on the grid as `divide` rounds.
fn least(node: &Node, axis: Axis, gap: f32, min: f32, whole: bool) -> f32 {
    let need = least_px(node, axis, gap, min);
    if !whole {
        return need;
    }
    let mut cells = need.ceil().max(min);
    // Rounding may take a cell from a nested part: the next whole size that
    // fits (a few cells at most).
    for _ in 0..64 {
        if fits(node, axis, cells, gap, min) {
            return cells;
        }
        cells += 1.;
    }
    cells
}

fn least_px(node: &Node, axis: Axis, gap: f32, min: f32) -> f32 {
    match node {
        Node::Leaf(_) => min,
        Node::Split {
            axis: own,
            ratio,
            first,
            second,
        } => {
            let (a, b) = (
                least_px(first, axis, gap, min),
                least_px(second, axis, gap, min),
            );
            if *own != axis {
                return a.max(b);
            }
            let r = ratio.clamp(0.001, 0.999);
            gap + (a / r).max(b / (1. - r))
        }
    }
}

/// Every split in `node`, laid out `extent` long along `axis` in whole
/// cells, keeps `min` along it.
fn fits(node: &Node, axis: Axis, extent: f32, gap: f32, min: f32) -> bool {
    match node {
        Node::Leaf(_) => extent >= min,
        Node::Split {
            axis: own,
            ratio,
            first,
            second,
        } => {
            if *own != axis {
                return fits(first, axis, extent, gap, min) && fits(second, axis, extent, gap, min);
            }
            let r = match axis {
                Axis::Row => Rect::new(0., 0., extent, 1.),
                Axis::Column => Rect::new(0., 0., 1., extent),
            };
            let [a, b] = divide(r, axis, *ratio, gap, true);
            let len = |r: Rect| match axis {
                Axis::Row => r.w,
                Axis::Column => r.h,
            };
            fits(first, axis, len(a), gap, min) && fits(second, axis, len(b), gap, min)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(usize),
    Split {
        axis: Axis,
        /// The first part's share of the room (less the gap).
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

/// The gap between two parts of a split, by the turns from the root
/// (`false` the first part) to the split it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub struct Splitter {
    pub path: Vec<bool>,
    pub axis: Axis,
    pub rect: Rect,
}

/// The editor region: splits by their ids, nested in both directions.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitTree {
    pub root: Node,
}

impl SplitTree {
    pub fn new(id: usize) -> SplitTree {
        SplitTree {
            root: Node::Leaf(id),
        }
    }

    /// The splits in reading order: a split's first part before its second.
    pub fn leaves(&self) -> Vec<usize> {
        fn walk(node: &Node, out: &mut Vec<usize>) {
            match node {
                Node::Leaf(id) => out.push(*id),
                Node::Split { first, second, .. } => {
                    walk(first, out);
                    walk(second, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }

    /// Puts `new` on `edge`'s side of `at`: the two take halves of what
    /// `at` had. False when `at` is not in the tree.
    pub fn split(&mut self, at: usize, edge: Edge, new: usize) -> bool {
        fn walk(node: &mut Node, at: usize, edge: Edge, new: usize) -> bool {
            match node {
                Node::Leaf(id) if *id == at => {
                    let (old, new) = (Box::new(Node::Leaf(at)), Box::new(Node::Leaf(new)));
                    let (first, second) = if edge.first() { (new, old) } else { (old, new) };
                    *node = Node::Split {
                        axis: edge.axis(),
                        ratio: 0.5,
                        first,
                        second,
                    };
                    true
                }
                Node::Leaf(_) => false,
                Node::Split { first, second, .. } => {
                    walk(first, at, edge, new) || walk(second, at, edge, new)
                }
            }
        }
        walk(&mut self.root, at, edge, new)
    }

    /// Takes `id` out; its neighbour takes the space. False for the last
    /// split, which stays, and for an id not in the tree.
    pub fn remove(&mut self, id: usize) -> bool {
        fn walk(node: &mut Node, id: usize) -> bool {
            let Node::Split { first, second, .. } = node else {
                return false;
            };
            if **first == Node::Leaf(id) {
                *node = (**second).clone();
                return true;
            }
            if **second == Node::Leaf(id) {
                *node = (**first).clone();
                return true;
            }
            walk(first, id) || walk(second, id)
        }
        walk(&mut self.root, id)
    }

    /// Every split's rectangle in `r`, parts `gap` apart; `whole` keeps
    /// whole cells (the tui skin).
    pub fn layout(&self, r: Rect, gap: f32, whole: bool) -> Vec<(usize, Rect)> {
        fn walk(node: &Node, r: Rect, gap: f32, whole: bool, out: &mut Vec<(usize, Rect)>) {
            match node {
                Node::Leaf(id) => out.push((*id, r)),
                Node::Split {
                    axis,
                    ratio,
                    first,
                    second,
                } => {
                    let [a, b] = divide(r, *axis, *ratio, gap, whole);
                    walk(first, a, gap, whole, out);
                    walk(second, b, gap, whole, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, r, gap, whole, &mut out);
        out
    }

    /// The gaps between parts, each over its split's whole side.
    pub fn splitters(&self, r: Rect, gap: f32, whole: bool) -> Vec<Splitter> {
        fn walk(
            node: &Node,
            r: Rect,
            gap: f32,
            whole: bool,
            path: &mut Vec<bool>,
            out: &mut Vec<Splitter>,
        ) {
            let Node::Split {
                axis,
                ratio,
                first,
                second,
            } = node
            else {
                return;
            };
            let [a, b] = divide(r, *axis, *ratio, gap, whole);
            let rect = match axis {
                Axis::Row => Rect::new(a.right(), r.y, gap, r.h),
                Axis::Column => Rect::new(r.x, a.bottom(), r.w, gap),
            };
            out.push(Splitter {
                path: path.clone(),
                axis: *axis,
                rect,
            });
            path.push(false);
            walk(first, a, gap, whole, path, out);
            path.pop();
            path.push(true);
            walk(second, b, gap, whole, path, out);
            path.pop();
        }
        let mut out = Vec::new();
        walk(&self.root, r, gap, whole, &mut Vec::new(), &mut out);
        out
    }

    /// The gap of the split at `path` dragged to the pointer (`x`, `y`):
    /// it stops where a split on either side, however deeply nested, would
    /// fall under `min` along the drag's axis (each side keeping the least
    /// its own splits need at their ratios, gaps included). `whole` keeps
    /// whole cells (the tui skin). Too small for both sides, the room is
    /// shared as their least needs are.
    #[allow(clippy::too_many_arguments)]
    pub fn drag_splitter(
        &mut self,
        path: &[bool],
        r: Rect,
        gap: f32,
        at: (f32, f32),
        min: f32,
        whole: bool,
    ) {
        let mut node = &mut self.root;
        let mut r = r;
        for turn in path {
            let Node::Split {
                axis,
                ratio,
                first,
                second,
            } = node
            else {
                return;
            };
            let [a, b] = divide(r, *axis, *ratio, gap, whole);
            (node, r) = if *turn { (second, b) } else { (first, a) };
        }
        if let Node::Split {
            axis,
            ratio,
            first,
            second,
        } = node
        {
            let (extent, pointer) = match axis {
                Axis::Row => (r.w, at.0 - r.x),
                Axis::Column => (r.h, at.1 - r.y),
            };
            let room = extent - gap;
            if room <= 0. {
                return;
            }
            let lo = least(first, *axis, gap, min, whole);
            let hi = room - least(second, *axis, gap, min, whole);
            let size = if lo <= hi {
                (pointer - gap / 2.).clamp(lo, hi)
            } else {
                let need = lo + (room - hi);
                room * lo / need
            };
            *ratio = size / room;
        }
    }

    /// The split beside `id` across `edge`: of those touching that side,
    /// the first one level with `id`'s own start.
    pub fn neighbour(&self, id: usize, edge: Edge) -> Option<usize> {
        let rects = self.layout(Rect::new(0., 0., 4096., 4096.), 0., false);
        let own = rects.iter().find(|(i, _)| *i == id)?.1;
        let touches = |r: &Rect| {
            let near = |a: f32, b: f32| (a - b).abs() < 0.01;
            let across = match edge {
                Edge::Left => near(r.right(), own.x),
                Edge::Right => near(r.x, own.right()),
                Edge::Top => near(r.bottom(), own.y),
                Edge::Bottom => near(r.y, own.bottom()),
            };
            let level = match edge.axis() {
                Axis::Row => r.y < own.bottom() && own.y < r.bottom(),
                Axis::Column => r.x < own.right() && own.x < r.right(),
            };
            across && level
        };
        rects
            .iter()
            .filter(|(i, r)| *i != id && touches(r))
            .min_by(|(_, a), (_, b)| {
                let key = |r: &Rect| match edge.axis() {
                    Axis::Row => r.y,
                    Axis::Column => r.x,
                };
                key(a).total_cmp(&key(b))
            })
            .map(|(i, _)| *i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_pixels_start_a_drag() {
        assert!(!drag_begins((430., 56.), (435., 56.), 6.));
        assert!(drag_begins((430., 56.), (436., 56.), 6.));
        assert!(drag_begins((430., 56.), (430., 50.), 6.));
    }

    /// The probe's split, 376-1272 by 36-772: left to 556, right from 1096.
    #[test]
    fn an_editor_split_has_five_zones() {
        let r = Rect::new(376., 36., 896., 736.);
        assert_eq!(editor_zone(r, 555., 400.), Zone::Edge(Edge::Left));
        assert_eq!(editor_zone(r, 556., 400.), Zone::Centre);
        assert_eq!(editor_zone(r, 1092., 400.), Zone::Centre);
        assert_eq!(editor_zone(r, 1096., 400.), Zone::Edge(Edge::Right));
        assert_eq!(editor_zone(r, 700., 219.), Zone::Edge(Edge::Top));
        assert_eq!(editor_zone(r, 700., 220.), Zone::Centre);
        assert_eq!(editor_zone(r, 700., 588.), Zone::Edge(Edge::Bottom));
        // A corner is the side's.
        assert_eq!(editor_zone(r, 380., 40.), Zone::Edge(Edge::Left));
        // The 528 wide split: 376-482 and 800-904.
        let r = Rect::new(376., 36., 528., 428.);
        assert_eq!(editor_zone(r, 481., 200.), Zone::Edge(Edge::Left));
        assert_eq!(editor_zone(r, 482., 200.), Zone::Centre);
        assert_eq!(editor_zone(r, 799., 200.), Zone::Edge(Edge::Right));
        assert_eq!(editor_zone(r, 600., 142.), Zone::Edge(Edge::Top));
        assert_eq!(editor_zone(r, 600., 358.), Zone::Edge(Edge::Bottom));
    }

    #[test]
    fn a_zone_fills_its_half() {
        let r = Rect::new(376., 36., 896., 736.);
        assert_eq!(
            zone_fill(r, Zone::Edge(Edge::Left)),
            Rect::new(376., 36., 448., 736.)
        );
        assert_eq!(
            zone_fill(r, Zone::Edge(Edge::Bottom)),
            Rect::new(376., 404., 896., 368.)
        );
        assert_eq!(zone_fill(r, Zone::Centre), r);
    }

    /// The left panel, 36-772 tall: zone edges at 220 and 588 (the probe's
    /// 12 px steps put them at 214 and 592).
    #[test]
    fn a_side_panel_splits_top_and_bottom_only() {
        let r = Rect::new(8., 36., 360., 736.);
        assert_eq!(
            panel_zone(Side::Left, false, r, 20., 100.),
            Zone::Edge(Edge::Top)
        );
        assert_eq!(panel_zone(Side::Left, false, r, 20., 400.), Zone::Centre);
        assert_eq!(
            panel_zone(Side::Right, false, r, 300., 700.),
            Zone::Edge(Edge::Bottom)
        );
        // No left or right zone.
        assert_eq!(panel_zone(Side::Left, false, r, 9., 400.), Zone::Centre);
    }

    #[test]
    fn the_bottom_panel_splits_left_and_right_only() {
        let r = Rect::new(376., 472., 896., 300.);
        assert_eq!(
            panel_zone(Side::Bottom, false, r, 400., 600.),
            Zone::Edge(Edge::Left)
        );
        assert_eq!(
            panel_zone(Side::Bottom, false, r, 1200., 600.),
            Zone::Edge(Edge::Right)
        );
        assert_eq!(panel_zone(Side::Bottom, false, r, 800., 480.), Zone::Centre);
    }

    #[test]
    fn a_panel_in_halves_refuses_a_second_split() {
        let r = Rect::new(8., 36., 360., 364.);
        for y in [40., 200., 390.] {
            assert_eq!(panel_zone(Side::Left, true, r, 100., y), Zone::Centre);
        }
        let r = Rect::new(376., 472., 444., 300.);
        assert_eq!(panel_zone(Side::Bottom, true, r, 380., 600.), Zone::Centre);
    }

    /// Right from x = 1184 (88 of 896), bottom from y = 700 (72 of 736).
    #[test]
    fn the_band_beside_a_closed_panel_asks_for_it() {
        let area = Rect::new(376., 36., 896., 736.);
        let closed = [false, true, true];
        assert_eq!(band(area, closed, &[], 1180., 400.), None);
        assert_eq!(
            band(area, closed, &[], 1184., 400.).map(|b| b.0),
            Some(Side::Right)
        );
        assert_eq!(band(area, closed, &[], 700., 696.), None);
        assert_eq!(
            band(area, closed, &[], 700., 700.).map(|b| b.0),
            Some(Side::Bottom)
        );
        // The left panel is open: no band on its side.
        assert_eq!(band(area, closed, &[], 380., 400.), None);
        assert_eq!(
            band(area, [true, true, true], &[], 380., 400.).map(|b| b.0),
            Some(Side::Left)
        );
        // Outside the editor area there is none.
        assert_eq!(band(area, [true; 3], &[], 100., 400.), None);
    }

    /// Over a tab row the band gives way to the row: an overflowing row's
    /// right end, a row's start at the left band, a low split's row in the
    /// bottom band. Below the row the band is there again.
    #[test]
    fn a_tab_row_wins_over_the_band() {
        let area = Rect::new(376., 36., 896., 736.);
        let rows = [
            // The upper split's row, the whole area's width.
            Rect::new(376., 36., 896., 36.),
            // A split 73 px tall at the area's foot: its row is in the band.
            Rect::new(376., 699., 896., 36.),
        ];
        let all = [true; 3];
        assert_eq!(band(area, all, &rows, 1260., 50.), None);
        assert_eq!(band(area, all, &rows, 380., 50.), None);
        assert_eq!(band(area, all, &rows, 700., 710.), None);
        assert_eq!(
            band(area, all, &rows, 1260., 80.).map(|b| b.0),
            Some(Side::Right)
        );
        assert_eq!(
            band(area, all, &rows, 380., 80.).map(|b| b.0),
            Some(Side::Left)
        );
        assert_eq!(
            band(area, all, &rows, 700., 740.).map(|b| b.0),
            Some(Side::Bottom)
        );
    }

    /// The probe's row: main.rs 388-475, config.json to 590, Cargo.toml to
    /// 710 (5 apart, closed up). main.rs pressed at 430: at 436 the drag
    /// starts and the pointer has passed main.rs's own centre (431), so the
    /// gap opens after config.json; config.json pressed at 430 in a row it
    /// leads (centre 443) leaves the gap where it was.
    #[test]
    fn the_gap_opens_past_the_centres_the_pointer_has_passed() {
        let row = Strip {
            start: 388.,
            tabs: vec![(0, 87.), (1, 110.), (2, 110.), (3, 95.)],
            spacing: 5.,
        };
        assert_eq!(row.enter(436.), 1);
        let row = Strip {
            start: 388.,
            tabs: vec![(0, 110.), (1, 110.), (2, 95.)],
            spacing: 5.,
        };
        assert_eq!(row.enter(436.), 0);
        assert_eq!(row.enter(2000.), 3);
        assert_eq!(Strip::default().enter(10.), 0);
    }

    /// The probe's sweep: config.json (110 wide) dragged from the row's
    /// start, Cargo.toml after the gap at 503-613: the gap passed it
    /// between 556 and 560, over its centre at 558.
    #[test]
    fn the_gap_moves_when_the_pointer_crosses_a_neighbours_centre() {
        let row = Strip {
            start: 388.,
            tabs: vec![(0, 110.), (1, 95.), (2, 126.)],
            spacing: 5.,
        };
        assert_eq!(row.cross(0, 110., 552., 556.), 0);
        assert_eq!(row.cross(0, 110., 556., 560.), 1);
        // It stays there on the way on, and on the way back until the
        // pointer is over Cargo.toml's centre again, now at 443.
        assert_eq!(row.cross(1, 110., 560., 600.), 1);
        assert_eq!(row.cross(1, 110., 600., 444.), 1);
        assert_eq!(row.cross(1, 110., 444., 440.), 0);
        // A still pointer moves nothing, wherever it is.
        assert_eq!(row.cross(1, 110., 440., 440.), 1);
        // One long step passes every centre on its way.
        assert_eq!(row.cross(0, 110., 400., 2000.), 3);
        assert_eq!(row.cross(3, 110., 2000., 300.), 0);
    }

    #[test]
    fn the_gap_follows_the_pointer_in_its_row_only() {
        let row = Strip {
            start: 388.,
            tabs: vec![(0, 110.), (1, 95.)],
            spacing: 5.,
        };
        let at = |index| Some(Target::PaneRow { pane: 7, index });
        // In the same row: from where it was, not from where it would open.
        assert_eq!(follow(at(1), at(0), Some(&row), 87., 440., 441.), at(1));
        assert_eq!(follow(at(0), at(0), Some(&row), 87., 440., 540.), at(1));
        // Come from elsewhere, it opens where the pointer came in.
        let other = Some(Target::PaneRow { pane: 9, index: 1 });
        assert_eq!(follow(other, at(0), Some(&row), 87., 440., 441.), at(0));
        assert_eq!(follow(None, at(0), Some(&row), 87., 440., 441.), at(0));
        let body = Some(Target::Pane {
            pane: 7,
            zone: Zone::Centre,
        });
        assert_eq!(follow(at(1), body, None, 87., 440., 441.), body);
    }

    /// In the tui skin a narrow strip shows some tabs only: the gap's index
    /// is the shown neighbour's.
    #[test]
    fn the_gap_counts_tabs_not_shown() {
        let strip = Strip {
            start: 10.,
            tabs: vec![(2, 40.), (3, 40.)],
            spacing: 0.,
        };
        assert_eq!(strip.enter(12.), 2);
        assert_eq!(strip.enter(40.), 3);
        assert_eq!(strip.enter(90.), 4);
        assert_eq!(strip.cross(2, 10., 12., 80.), 4);
        assert_eq!(strip.cross(4, 10., 80., 12.), 2);
    }

    /// main.rs dragged over its right-hand neighbour: the neighbour closes
    /// up and the gap opens after it (the bug: this drop did nothing).
    #[test]
    fn the_dragged_tab_leaves_the_row_and_a_gap_opens() {
        use Slot::{Gap, Tab};
        assert_eq!(
            row_shown(3, Some(0), Some(1)),
            vec![
                Tab {
                    index: 1,
                    closed: 0
                },
                Gap,
                Tab {
                    index: 2,
                    closed: 1
                }
            ]
        );
        // At the row's end, and in a row the tab is not from.
        assert_eq!(
            row_shown(2, Some(1), Some(1)),
            vec![
                Tab {
                    index: 0,
                    closed: 0
                },
                Gap
            ]
        );
        assert_eq!(
            row_shown(2, None, Some(0)),
            vec![
                Gap,
                Tab {
                    index: 0,
                    closed: 0
                },
                Tab {
                    index: 1,
                    closed: 1
                }
            ]
        );
        // Over a body the row only closes up; no drag, no change.
        assert_eq!(
            row_shown(2, Some(0), None),
            vec![Tab {
                index: 1,
                closed: 0
            }]
        );
        assert_eq!(
            row_shown(1, None, None),
            vec![Tab {
                index: 0,
                closed: 0
            }]
        );
        assert_eq!(row_shown(0, None, Some(0)), vec![Gap]);
        assert_eq!(insert_index(Some(1), 2), 1);
        assert_eq!(insert_index(Some(9), 2), 2);
        assert_eq!(insert_index(None, 2), 2);
    }

    fn pane(id: usize, rect: Rect) -> PaneGeometry {
        PaneGeometry {
            id,
            rect,
            row: 36.,
            strip: Strip {
                start: rect.x + 12.,
                tabs: vec![(0, 100.), (1, 100.)],
                spacing: 5.,
            },
        }
    }

    #[test]
    fn the_target_is_a_row_a_body_or_a_panel() {
        let panes = [
            pane(7, Rect::new(376., 36., 444., 736.)),
            pane(9, Rect::new(828., 36., 444., 736.)),
        ];
        let halves = [HalfGeometry {
            side: Side::Left,
            id: 3,
            rect: Rect::new(8., 36., 360., 736.),
            row: 40.,
            strip: Strip::default(),
            split: false,
        }];
        assert_eq!(
            target(&panes, &halves, 900., 50.),
            Some(Target::PaneRow { pane: 9, index: 1 })
        );
        assert_eq!(
            target(&panes, &halves, 600., 400.),
            Some(Target::Pane {
                pane: 7,
                zone: Zone::Centre
            })
        );
        assert_eq!(
            target(&panes, &halves, 380., 400.),
            Some(Target::Pane {
                pane: 7,
                zone: Zone::Edge(Edge::Left)
            })
        );
        assert_eq!(
            target(&panes, &halves, 100., 700.),
            Some(Target::Half {
                side: Side::Left,
                half: 3,
                zone: Zone::Edge(Edge::Bottom)
            })
        );
        assert_eq!(
            target(&panes, &halves, 100., 50.),
            Some(Target::HalfRow {
                side: Side::Left,
                half: 3,
                index: 0
            })
        );
        // The gap between islands is nothing's.
        assert_eq!(target(&panes, &halves, 824., 400.), None);
    }

    #[test]
    fn the_frame_brightens_towards_the_pointer() {
        // The probe's split (896 x 736): 0.99 at 51 px, 0.54 at 225,
        // 0.25 at 343, none from 442 on.
        let split = Rect::new(376., 36., 896., 736.);
        let near = |t: f32, want: f32| (t - want).abs() < 0.03;
        assert_eq!(frame_highlight(0., split), 1.);
        assert!(near(frame_highlight(51., split), 0.99));
        assert!(near(frame_highlight(225., split), 0.54));
        assert!(near(frame_highlight(343., split), 0.25));
        assert_eq!(frame_highlight(450., split), 0.);
        // The left panel (360 wide): 0.73 at 75 px, 0.47 at 125, none past 216.
        let panel = Rect::new(8., 36., 360., 736.);
        assert!(near(frame_highlight(75., panel), 0.73));
        assert!(near(frame_highlight(125., panel), 0.47));
        assert_eq!(frame_highlight(217., panel), 0.);
    }

    /// The probe: the left zone on 376-1272 gave 376-820 and 828-1272.
    #[test]
    fn a_side_drop_halves_the_split() {
        let mut tree = SplitTree::new(1);
        assert!(tree.split(1, Edge::Left, 2));
        let r = Rect::new(376., 36., 896., 736.);
        assert_eq!(
            tree.layout(r, 8., false),
            vec![
                (2, Rect::new(376., 36., 444., 736.)),
                (1, Rect::new(828., 36., 444., 736.)),
            ]
        );
        assert_eq!(tree.leaves(), vec![2, 1]);
        assert!(!tree.split(5, Edge::Top, 6));
    }

    /// Left, then top, then left again: a column in two rows, the upper
    /// row in two columns.
    #[test]
    fn splits_nest_in_both_directions() {
        let mut tree = SplitTree::new(1);
        tree.split(1, Edge::Left, 2);
        tree.split(2, Edge::Top, 3);
        tree.split(3, Edge::Left, 4);
        assert_eq!(tree.leaves(), vec![4, 3, 2, 1]);
        let r = Rect::new(0., 0., 808., 408.);
        let rects = tree.layout(r, 8., false);
        assert_eq!(rects[0], (4, Rect::new(0., 0., 196., 200.)));
        assert_eq!(rects[1], (3, Rect::new(204., 0., 196., 200.)));
        assert_eq!(rects[2], (2, Rect::new(0., 208., 400., 200.)));
        assert_eq!(rects[3], (1, Rect::new(408., 0., 400., 408.)));
        let gaps = tree.splitters(r, 8., false);
        assert_eq!(gaps.len(), 3);
        assert_eq!(gaps[0].path, Vec::<bool>::new());
        assert_eq!(gaps[0].rect, Rect::new(400., 0., 8., 408.));
        assert_eq!(gaps[1].path, vec![false]);
        assert_eq!(gaps[1].axis, Axis::Column);
        assert_eq!(gaps[1].rect, Rect::new(0., 200., 400., 8.));
        assert_eq!(gaps[2].path, vec![false, false]);
        assert_eq!(gaps[2].rect, Rect::new(196., 0., 8., 200.));
    }

    #[test]
    fn an_emptied_split_gives_its_space_to_its_neighbour() {
        let mut tree = SplitTree::new(1);
        tree.split(1, Edge::Right, 2);
        tree.split(2, Edge::Bottom, 3);
        assert!(tree.remove(2));
        assert_eq!(tree.leaves(), vec![1, 3]);
        assert_eq!(
            tree.layout(Rect::new(0., 0., 108., 50.), 8., false),
            vec![
                (1, Rect::new(0., 0., 50., 50.)),
                (3, Rect::new(58., 0., 50., 50.)),
            ]
        );
        assert!(tree.remove(1));
        assert_eq!(tree, SplitTree::new(3));
        // The last split stays.
        assert!(!tree.remove(3));
        assert!(!tree.remove(8));
    }

    #[test]
    fn neighbours_are_found_by_direction() {
        // 4 | 3
        // --+--   | 1
        //   2
        let mut tree = SplitTree::new(1);
        tree.split(1, Edge::Left, 2);
        tree.split(2, Edge::Top, 3);
        tree.split(3, Edge::Left, 4);
        assert_eq!(tree.neighbour(4, Edge::Right), Some(3));
        assert_eq!(tree.neighbour(3, Edge::Right), Some(1));
        assert_eq!(tree.neighbour(3, Edge::Left), Some(4));
        assert_eq!(tree.neighbour(4, Edge::Bottom), Some(2));
        assert_eq!(tree.neighbour(2, Edge::Top), Some(4));
        assert_eq!(tree.neighbour(1, Edge::Left), Some(3));
        assert_eq!(tree.neighbour(2, Edge::Right), Some(1));
        assert_eq!(tree.neighbour(1, Edge::Right), None);
        assert_eq!(tree.neighbour(4, Edge::Top), None);
        assert_eq!(tree.neighbour(9, Edge::Top), None);
    }

    #[test]
    fn a_splitter_drags_to_the_pointer_and_keeps_the_minimum() {
        let mut tree = SplitTree::new(1);
        tree.split(1, Edge::Right, 2);
        tree.split(2, Edge::Bottom, 3);
        let r = Rect::new(100., 0., 808., 408.);
        tree.drag_splitter(&[], r, 8., (304., 0.), 73., false);
        assert_eq!(
            tree.layout(r, 8., false)[0].1,
            Rect::new(100., 0., 200., 408.)
        );
        tree.drag_splitter(&[], r, 8., (0., 0.), 73., false);
        assert_eq!(tree.layout(r, 8., false)[0].1.w, 73.);
        // The nested one, by the pointer's y inside its own split.
        tree.drag_splitter(&[true], r, 8., (500., 104.), 73., false);
        let rects = tree.layout(r, 8., false);
        assert_eq!(rects[1].1.h, 100.);
        assert_eq!(rects[2].1.y, 108.);
        tree.drag_splitter(&[true], r, 8., (500., 4000.), 73., false);
        assert_eq!(tree.layout(r, 8., false)[2].1.h, 73.);
    }

    /// 1 | 2      the outer gap dragged left stops where 1 and 3 keep 73
    ///   | 3 | 4  each with the gap between them, not where 1 alone would.
    #[test]
    fn a_splitter_keeps_the_minimum_of_nested_splits() {
        let mut tree = SplitTree::new(1);
        tree.split(1, Edge::Right, 2);
        tree.split(2, Edge::Bottom, 3);
        tree.split(3, Edge::Right, 4);
        let r = Rect::new(0., 0., 808., 408.);
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        // Right as far as it goes: 3 and 4 side by side need 73 + 8 + 73.
        tree.drag_splitter(&[], r, 8., (800., 0.), 73., false);
        let rects = tree.layout(r, 8., false);
        assert!(near(rects[0].1.w, 800. - 154.));
        assert!(near(rects[2].1.w, 73.) && near(rects[3].1.w, 73.));
        // Left: 1 alone needs 73; 2 above is no narrower than 3 and 4.
        tree.drag_splitter(&[], r, 8., (0., 0.), 73., false);
        assert!(near(tree.layout(r, 8., false)[0].1.w, 73.));
        // A nested part off the middle (3 at a quarter) needs more room:
        // 73 / 0.25 + 8, so the outer gap stops at 800 - 300.
        tree.drag_splitter(&[true, true], r, 8., (81. + 183.75, 0.), 73., false);
        tree.drag_splitter(&[], r, 8., (800., 0.), 73., false);
        let rects = tree.layout(r, 8., false);
        assert!(near(rects[2].1.w, 73.), "{rects:?}");
        assert!(rects.iter().all(|(_, r)| r.w >= 72.99));
        // Across: the nested column on the first side.
        let mut tree = SplitTree::new(1);
        tree.split(1, Edge::Bottom, 2);
        tree.split(1, Edge::Bottom, 3);
        tree.drag_splitter(&[], r, 8., (0., 0.), 73., false);
        let rects = tree.layout(r, 8., false);
        assert!(
            near(rects[0].1.h, 73.) && near(rects[1].1.h, 73.),
            "{rects:?}"
        );
        tree.drag_splitter(&[], r, 8., (0., 400.), 73., false);
        assert!(near(tree.layout(r, 8., false)[2].1.h, 73.));
    }

    /// On cells: 4 each, the rounding of a nested part counted.
    #[test]
    fn a_splitter_keeps_whole_minimums_on_cells() {
        let mut tree = SplitTree::new(1);
        tree.split(1, Edge::Right, 2);
        tree.split(1, Edge::Right, 3);
        let r = Rect::new(0., 0., 40., 20.);
        tree.drag_splitter(&[], r, 1., (40., 0.), 4., true);
        let rects = tree.layout(r, 1., true);
        assert_eq!(rects[2].1.w, 4.);
        tree.drag_splitter(&[], r, 1., (0., 0.), 4., true);
        let rects = tree.layout(r, 1., true);
        assert_eq!((rects[0].1.w, rects[1].1.w), (4., 4.));
        assert!(rects.iter().all(|(_, r)| r.w >= 4.));
        // Too small for both sides: shared as their needs are (9 against 4).
        let small = Rect::new(0., 0., 12., 20.);
        tree.drag_splitter(&[], small, 1., (0., 0.), 4., true);
        let rects = tree.layout(small, 1., true);
        assert_eq!(rects[2].1.w, 3.);
    }

    /// The probe: the upper half stopped at 36-109, the lower at 699-772.
    #[test]
    fn a_panels_halves_keep_73_px() {
        let r = Rect::new(8., 36., 360., 736.);
        assert_eq!(
            half_rects(Side::Left, r, 0.5, 8., false),
            [
                Rect::new(8., 36., 360., 364.),
                Rect::new(8., 408., 360., 364.)
            ]
        );
        let ratio = half_ratio(736., 8., 0., 73.);
        let [top, _] = half_rects(Side::Left, r, ratio, 8., false);
        assert_eq!((top.y, top.bottom()), (36., 109.));
        let ratio = half_ratio(736., 8., 736., 73.);
        let [_, bottom] = half_rects(Side::Left, r, ratio, 8., false);
        assert!((bottom.y - 699.).abs() < 0.01 && (bottom.bottom() - 772.).abs() < 0.01);
        // The bottom panel's halves lie side by side.
        let [a, b] = half_rects(
            Side::Bottom,
            Rect::new(376., 472., 896., 300.),
            0.5,
            8.,
            false,
        );
        assert_eq!((a.x, a.right(), b.x, b.right()), (376., 820., 828., 1272.));
        // Too small for two: halved.
        assert_eq!(half_ratio(100., 8., 90., 73.), 0.5);
    }

    #[test]
    fn cells_stay_whole() {
        let mut tree = SplitTree::new(1);
        tree.split(1, Edge::Right, 2);
        tree.split(2, Edge::Bottom, 3);
        let rects = tree.layout(Rect::new(32., 0., 88., 30.), 1., true);
        assert_eq!(rects[0].1, Rect::new(32., 0., 44., 30.));
        assert_eq!(rects[1].1, Rect::new(77., 0., 43., 15.));
        assert_eq!(rects[2].1, Rect::new(77., 16., 43., 14.));
        let [a, b] = half_rects(Side::Left, Rect::new(1., 0., 30., 29.), 0.5, 1., true);
        assert_eq!((a.h, b.y, b.h), (14., 15., 14.));
    }
}
