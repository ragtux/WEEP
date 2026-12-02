use gpui::{
    canvas, deferred, point, size, AvailableSpace, Bounds, IntoElement, Pixels, Size, Styled,
};

/// Lays the menu out after the trigger, so scrolling or resizing the window
/// updates both the anchor and the available space in the same frame.
pub(crate) fn overlay(
    menu: impl IntoElement,
    placement: impl FnOnce(Bounds<Pixels>, Bounds<Pixels>) -> Bounds<Pixels> + 'static,
) -> impl IntoElement {
    let mut menu = menu.into_any_element();
    deferred(
        canvas(
            move |anchor, window, cx| {
                let bounds = placement(
                    anchor,
                    Bounds::new(Default::default(), window.viewport_size()),
                );
                menu.prepaint_as_root(
                    bounds.origin,
                    bounds.size.map(AvailableSpace::Definite),
                    window,
                    cx,
                );
                menu
            },
            |_, mut menu, window, cx| menu.paint(window, cx),
        )
        .absolute()
        .inset_0(),
    )
}

/// Opens below the trigger when possible. A long list scrolls on the side
/// with more space, leaving the trigger visible for a second click.
pub(crate) fn dropdown(
    trigger: Bounds<Pixels>,
    desired: Size<Pixels>,
    viewport: Bounds<Pixels>,
    gap: Pixels,
) -> Bounds<Pixels> {
    let width = desired.width.min(viewport.size.width);
    let left = trigger.left().clamp(
        viewport.left(),
        (viewport.right() - width).max(viewport.left()),
    );
    let below = (trigger.bottom() + gap).clamp(viewport.top(), viewport.bottom());
    let above = (trigger.top() - gap).clamp(viewport.top(), viewport.bottom());
    let room_below = viewport.bottom() - below;
    let room_above = above - viewport.top();
    let (top, height) = if desired.height <= room_below || room_below >= room_above {
        (below, desired.height.min(room_below))
    } else {
        let height = desired.height.min(room_above);
        (above - height, height)
    };
    Bounds::new(point(left, top), size(width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, Point};

    #[test]
    fn dropdown_fits_on_the_available_side_and_inside_the_right_edge() {
        let viewport = Bounds::new(Point::default(), size(px(400.), px(300.)));
        let trigger = |y| Bounds::new(point(px(340.), px(y)), size(px(50.), px(20.)));
        let layout = |y, height| dropdown(trigger(y), size(px(160.), px(height)), viewport, px(4.));
        assert_eq!(layout(20., 150.).origin, point(px(240.), px(44.)));
        assert_eq!(layout(255., 150.).origin, point(px(240.), px(101.)));
        let long = layout(160., 400.);
        assert_eq!(long.top(), px(0.));
        assert_eq!(long.bottom(), px(156.));
    }
}
