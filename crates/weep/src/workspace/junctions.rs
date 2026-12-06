//! Resizing at a junction (WEEP's own, Fleet has none; `docs/fleet-probe.md`,
//! "Junctions"): where a gap running top to bottom meets one running left to
//! right, a press drags them all at once, each along its own axis, through
//! the very drag each gap has alone (its minimums, ratios and a panel's
//! collapse unchanged). `tiling::junctions` finds them from what was laid
//! out; this places their hit zones over the gaps (winning over the single
//! splitters there), lights the gaps' resize lines and feeds the pointer to
//! each gap's drag.

use super::*;
use crate::tiling::{self, Gap, Islands, Junction, Rect};
use gpui::{CursorStyle, MouseUpEvent};

/// The value gpui carries while a junction is dragged.
pub(super) struct JunctionDrag {
    pub junction: Junction,
}

/// The junction under the pointer, the one pressed (before gpui's drag
/// starts) and the one being dragged: their gaps' lines show hovered or
/// pressed.
#[derive(Default)]
pub(super) struct JunctionState {
    hovered: Option<Junction>,
    pressed: Option<Junction>,
    dragged: Option<Junction>,
}

fn rect(b: Bounds<Pixels>) -> Rect {
    Rect::new(
        f32::from(b.origin.x),
        f32::from(b.origin.y),
        f32::from(b.size.width),
        f32::from(b.size.height),
    )
}

/// The same gaps meet there (the crossing itself moves as they do).
fn same(a: &Junction, b: &Junction) -> bool {
    a.x == b.x && a.y == b.y
}

/// What the Fleet skin's islands were laid out as: each open panel's
/// bounds with its halves' ratio, the editor region. None before the first
/// layout.
type Laid = (
    [Option<(Rc<Cell<Bounds<Pixels>>>, Option<f32>)>; 3],
    Rc<Cell<Bounds<Pixels>>>,
);

fn islands(laid: &Laid) -> Option<Islands> {
    let editor = rect(laid.1.get());
    if editor.w <= 0. || editor.h <= 0. {
        return None;
    }
    let mut panels = [None; 3];
    for (n, p) in laid.0.iter().enumerate() {
        if let Some((bounds, halves)) = p {
            let r = rect(bounds.get());
            if r.w > 0. && r.h > 0. {
                panels[n] = Some((r, *halves));
            }
        }
    }
    Some(Islands { panels, editor })
}

impl Workspace {
    /// The gap's line lit by a junction: `Some(true)` while one moving it is
    /// dragged, `Some(false)` while one is hovered.
    pub(super) fn gap_lit(&self, gap: &Gap) -> Option<bool> {
        let j = &self.junctions;
        if j.dragged
            .as_ref()
            .or(j.pressed.as_ref())
            .is_some_and(|j| j.has(gap))
        {
            Some(true)
        } else if self.junctions.hovered.as_ref().is_some_and(|j| j.has(gap)) {
            Some(false)
        } else {
            None
        }
    }

    fn laid(&self) -> Laid {
        let panel = |side: Side| {
            let p = self.panel(side);
            p.open.then(|| {
                let halves = (self.halves_shown(side).len() == 2).then_some(p.ratio);
                (p.bounds.clone(), halves)
            })
        };
        (
            [panel(Side::Left), panel(Side::Bottom), panel(Side::Right)],
            self.editor_area.clone(),
        )
    }

    /// Forgets a junction that is no longer laid out or no longer dragged.
    fn settle_junctions(&mut self, laid: &[Junction], cx: &App) {
        if self.junctions.dragged.is_some() && !cx.has_active_drag() {
            self.junctions.dragged = None;
            self.junctions.pressed = None;
        }
        if let Some(h) = &self.junctions.hovered {
            if !laid.iter().any(|j| same(j, h)) {
                self.junctions.hovered = None;
            }
        }
    }

    /// A junction's hit zone, placed by `place`: the four-way cursor, the
    /// drag, and its gaps lit while hovered.
    fn junction_zone(
        &self,
        n: usize,
        j: Junction,
        place: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let (hovered, pressed) = (j.clone(), j.clone());
        let release = cx.listener(|this, _: &MouseUpEvent, _, cx| {
            if this.junctions.pressed.take().is_some() {
                cx.notify();
            }
        });
        div()
            .id(ElementId::NamedInteger("junction".into(), n as u64))
            .absolute()
            .map(place)
            // Over the single splitters; not while dragged, so the release
            // still reaches the window's drop (which saves the layout).
            .when(self.junctions.dragged.is_none(), |d| d.occlude())
            // gpui has no four-way move cursor on any platform: the crosshair
            // is the nearest every platform draws.
            .cursor(CursorStyle::Crosshair)
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let now = &mut this.junctions.hovered;
                if *over {
                    *now = Some(hovered.clone());
                } else if now.as_ref().is_some_and(|h| same(h, &hovered)) {
                    *now = None;
                } else {
                    return;
                }
                cx.notify();
            }))
            // Pressed at once, as a single gap's line is, before the drag starts.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.junctions.pressed = Some(pressed.clone());
                    cx.notify();
                }),
            )
            .on_mouse_up(MouseButton::Left, release)
            .on_drag(JunctionDrag { junction: j }, |_, _, _, cx| {
                cx.new(|_| EmptyView)
            })
            .into_any_element()
    }

    /// The Fleet skin's junctions over the content area, in window
    /// coordinates from last frame's layout; a layout that has moved since
    /// asks for another frame, so the zones follow a resize.
    pub(super) fn render_fleet_junctions(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let m = *cx.global::<Metrics>();
        let laid = self.laid();
        let tree = self.splits_shown(cx);
        let find = move |laid: &Laid, tree: &tiling::SplitTree| {
            islands(laid).map_or(Vec::new(), |islands| {
                tiling::junctions(
                    &tiling::gaps(&islands, tree, m.island_margin, false),
                    m.junction_reach,
                )
            })
        };
        let js = find(&laid, &tree);
        self.settle_junctions(&js, cx);
        if cx.has_active_drag() && self.junctions.dragged.is_none() {
            return Vec::new();
        }
        let used: Vec<Rect> = js.iter().map(|j| j.hit).collect();
        let mut out: Vec<gpui::AnyElement> = js
            .into_iter()
            .enumerate()
            .map(|(n, j)| {
                let hit = j.hit;
                self.junction_zone(
                    n,
                    j,
                    |d| d.left(px(hit.x)).top(px(hit.y)).w(px(hit.w)).h(px(hit.h)),
                    cx,
                )
            })
            .collect();
        out.push(
            canvas(
                move |_, window, _| {
                    let now: Vec<Rect> = find(&laid, &tree).iter().map(|j| j.hit).collect();
                    if now != used {
                        crate::skin::redraw(window);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_0()
            .into_any_element(),
        );
        out
    }

    /// The tui skin's junctions: the cell where two gap cells cross, from
    /// the grid as laid out this frame (`islands` in cells, `place` puts a
    /// cell rectangle on the grid).
    pub(super) fn render_tui_junctions(
        &mut self,
        islands: Islands,
        place: impl Fn(Stateful<Div>, Rect) -> Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let tree = self.splits_shown(cx);
        let js = tiling::junctions(&tiling::gaps(&islands, &tree, 1., true), 0.);
        self.settle_junctions(&js, cx);
        if cx.has_active_drag() && self.junctions.dragged.is_none() {
            return Vec::new();
        }
        js.into_iter()
            .enumerate()
            .map(|(n, j)| {
                let hit = j.hit;
                self.junction_zone(n, j, |d| place(d, hit), cx)
            })
            .collect()
    }

    /// The pointer dragging a junction: each gap it moves takes the
    /// pointer's coordinate along its own axis, as its own drag would.
    pub(super) fn junction_moved(
        &mut self,
        j: Junction,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        for gap in j.moves() {
            match gap {
                Gap::Panel(side) => self.splitter_moved(*side, at, window, cx),
                Gap::Half(side) => self.half_gap_moved(*side, at, cx),
                Gap::Split(path) => self.split_gap_moved(path, at, cx),
            }
        }
        self.junctions.dragged = Some(j);
    }

    pub(super) fn junction_dropped(&mut self, cx: &mut Context<Self>) {
        self.junctions.dragged = None;
        self.junctions.pressed = None;
        self.save_layout();
        cx.notify();
    }
}
