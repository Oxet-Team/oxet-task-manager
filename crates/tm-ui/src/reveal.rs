//! Keeps what the keyboard is on inside its scrolling area.

use gpui::{
    AnyElement, Bounds, IntoElement, Pixels, Point, ScrollHandle, Styled, canvas, point, px,
};
use std::cell::Cell;
use std::rc::Rc;

/// Set when the keyboard moved, cleared once the new place has been shown. The
/// mouse wheel can then scroll away from it freely.
pub(crate) type RevealRequest = Rc<Cell<bool>>;

/// Scroll positions of the areas that hold editable parts, besides the tables.
#[derive(Default)]
pub(crate) struct PartScrolls {
    pub(crate) tabs: ScrollHandle,
    pub(crate) devices: ScrollHandle,
    pub(crate) tiles: ScrollHandle,
    pub(crate) device_page: ScrollHandle,
    pub(crate) add_panel: ScrollHandle,
    pub(crate) hidden_parts: ScrollHandle,
    pub(crate) command_center: ScrollHandle,
    pub(crate) settings: ScrollHandle,
}

/// Scroll offset that brings a part into view, moving as little as possible.
/// A part larger than the view shows its start. Areas only scroll along the
/// axes in `limit` that are above zero.
fn reveal_offset(
    part: Bounds<Pixels>,
    view: Bounds<Pixels>,
    offset: Point<Pixels>,
    limit: Point<Pixels>,
) -> Point<Pixels> {
    let axis = |start: Pixels, end: Pixels, from: Pixels, to: Pixels, offset, limit| {
        if limit <= px(0.0) {
            offset
        } else if start < from || end - start > to - from {
            offset + from - start
        } else if end > to {
            offset + to - end
        } else {
            offset
        }
    };
    point(
        axis(
            part.left(),
            part.right(),
            view.left(),
            view.right(),
            offset.x,
            limit.x,
        ),
        axis(
            part.top(),
            part.bottom(),
            view.top(),
            view.bottom(),
            offset.y,
            limit.y,
        ),
    )
}

/// Invisible child of the part the keyboard is on. When asked to, it scrolls
/// `scroll` until that part is visible.
pub(crate) fn reveal_marker(request: &RevealRequest, scroll: &ScrollHandle) -> AnyElement {
    let (request, scroll) = (request.clone(), scroll.clone());
    canvas(
        move |part, window, _| {
            if !request.take() {
                return;
            }
            let offset = scroll.offset();
            let next = reveal_offset(part, scroll.bounds(), offset, scroll.max_offset());
            if next != offset {
                // This frame is already laid out, so it shows in the next one.
                scroll.set_offset(next);
                window.request_animation_frame();
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn a_hidden_part_scrolls_just_into_view() {
        let view = at(100.0, 50.0, 400.0, 300.0);
        let limit = point(px(900.0), px(900.0));
        let offset = point(px(-200.0), px(-80.0));
        let moved = |part| reveal_offset(part, view, offset, limit);
        // Already visible.
        assert_eq!(moved(at(150.0, 60.0, 90.0, 30.0)), offset);
        // Past the right edge by 40, and past the left edge by 30.
        assert_eq!(moved(at(450.0, 60.0, 90.0, 30.0)).x, px(-240.0));
        assert_eq!(moved(at(70.0, 60.0, 90.0, 30.0)).x, px(-170.0));
        // Below the bottom by 20, and above the top by 10.
        assert_eq!(moved(at(150.0, 340.0, 90.0, 30.0)).y, px(-100.0));
        assert_eq!(moved(at(150.0, 40.0, 90.0, 30.0)).y, px(-70.0));
    }

    #[test]
    fn a_part_larger_than_the_view_shows_its_start() {
        let view = at(0.0, 0.0, 400.0, 100.0);
        let limit = point(px(0.0), px(900.0));
        let part = at(0.0, 60.0, 400.0, 250.0);
        let moved = reveal_offset(part, view, point(px(0.0), px(0.0)), limit);
        assert_eq!(moved.y, px(-60.0));
    }

    #[test]
    fn an_area_never_scrolls_across_its_axis() {
        let view = at(0.0, 0.0, 400.0, 40.0);
        let limit = point(px(500.0), px(0.0));
        let part = at(380.0, 5.0, 60.0, 60.0);
        let moved = reveal_offset(part, view, point(px(0.0), px(0.0)), limit);
        assert_eq!(moved, point(px(-40.0), px(0.0)));
    }
}
