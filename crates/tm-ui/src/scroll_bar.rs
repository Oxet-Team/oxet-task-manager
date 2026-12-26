//! Scroll bars for everything that scrolls.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Along, AnyElement, App, Axis, Bounds, DispatchPhase, Element, ElementId, GlobalElementId,
    Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderOnce, ScrollHandle,
    Stateful, StatefulInteractiveElement, Window, fill, point, px, size,
};

use crate::theme::rgba;

/// Shortest handle, so a long list still has one that can be grabbed.
const SHORTEST: f32 = 28.0;
/// Space at the edge of an area that belongs to its scroll bar.
pub(crate) const STRIP: f32 = 10.0;
const THIN: f32 = 3.0;
const WIDE: f32 = 6.0;
/// Between the handle and the edges.
const GAP: f32 = 2.0;

/// The choice in Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScrollBarMode {
    /// Thin, and wide under the pointer.
    #[default]
    Automatic,
    /// Always wide.
    Wide,
    Hidden,
}

impl ScrollBarMode {
    pub(crate) const ALL: [Self; 3] = [Self::Automatic, Self::Wide, Self::Hidden];

    pub(crate) fn pref_value(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Wide => "wide",
            Self::Hidden => "hidden",
        }
    }

    pub(crate) fn from_pref(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|mode| mode.pref_value() == value)
            .unwrap_or_default()
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Wide => "Always wide",
            Self::Hidden => "Hidden",
        }
    }
}

thread_local! {
    static MODE: Cell<ScrollBarMode> = const { Cell::new(ScrollBarMode::Automatic) };
}

/// Like the theme, set before each drawing.
pub(crate) fn set_scroll_bar_mode(mode: ScrollBarMode) {
    MODE.set(mode);
}

/// How far an area is scrolled in one direction, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scrolled {
    /// Length that is on screen.
    view: f32,
    /// Length that is not.
    hidden: f32,
    /// How much of the hidden length is before the view.
    at: f32,
}

/// The handle of a scroll bar, measured from the start of its track.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Handle {
    start: f32,
    length: f32,
}

/// What pressing on a scroll bar does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    /// Drags the handle, held this far from its start.
    Hold(f32),
    /// Moves here.
    Page(f32),
}

impl Scrolled {
    fn handle(self, track: f32) -> Option<Handle> {
        if self.hidden < 1.0 || track < SHORTEST {
            return None;
        }
        let length = (track * self.view / (self.view + self.hidden)).clamp(SHORTEST, track);
        let start = (track - length) * (self.at / self.hidden).clamp(0.0, 1.0);
        Some(Handle { start, length })
    }

    /// Where to scroll to for a handle that starts here.
    fn dragged(self, track: f32, start: f32) -> f32 {
        let room = track - self.handle(track).map_or(track, |handle| handle.length);
        if room <= 0.0 {
            return self.at;
        }
        self.hidden * (start / room).clamp(0.0, 1.0)
    }

    fn press(self, track: f32, pointer: f32) -> Option<Press> {
        let handle = self.handle(track)?;
        let held = pointer - handle.start;
        let page = |to: f32| Press::Page(to.clamp(0.0, self.hidden));
        Some(if held < 0.0 {
            page(self.at - self.view)
        } else if held > handle.length {
            page(self.at + self.view)
        } else {
            Press::Hold(held)
        })
    }
}

/// What the pointer does with the bars of one area.
#[derive(Clone, Copy, Default, PartialEq)]
struct Pointer {
    over: Option<Axis>,
    /// The bar that is dragged, and how far from its start it is held.
    held: Option<(Axis, f32)>,
}

/// One bar, as it is on screen now.
#[derive(Clone)]
pub(crate) struct Bar {
    axis: Axis,
    scroll: ScrollHandle,
    scrolled: Scrolled,
    /// Start and length of the track, in the window.
    track: (f32, f32),
    strip: Bounds<Pixels>,
    hitbox: Hitbox,
}

impl Bar {
    fn along(&self, at: Point<Pixels>) -> f32 {
        at.along(self.axis).as_f32() - self.track.0
    }

    fn scroll_to(&self, at: f32) {
        let offset = self.scroll.offset();
        self.scroll.set_offset(match self.axis {
            Axis::Vertical => point(offset.x, px(-at)),
            Axis::Horizontal => point(px(-at), offset.y),
        });
    }

    fn paint(&self, wide: bool, window: &mut Window) {
        let Some(handle) = self.scrolled.handle(self.track.1) else {
            return;
        };
        let strip = self.strip;
        let across = strip.size.along(self.axis.invert()).as_f32();
        let thickness = if wide {
            WIDE.min(across - 2.0 * GAP).max(THIN)
        } else {
            THIN
        };
        let side = across - GAP - thickness;
        let place = |start: f32, length: f32| match self.axis {
            Axis::Vertical => Bounds::new(
                point(strip.left() + px(side), px(start)),
                size(px(thickness), px(length)),
            ),
            Axis::Horizontal => Bounds::new(
                point(px(start), strip.top() + px(side)),
                size(px(length), px(thickness)),
            ),
        };
        let round = px(thickness / 2.0);
        if wide {
            let track = place(self.track.0, self.track.1);
            window.paint_quad(fill(track, rgba(0x8e8e8e2e)).corner_radii(round));
        }
        let color = rgba(if wide { 0x8e8e8eff } else { 0x8e8e8ecc });
        let handle = place(self.track.0 + handle.start, handle.length);
        window.paint_quad(fill(handle, color).corner_radii(round));
    }
}

/// An area with its scroll bars on top. It takes the same space as without.
pub(crate) struct ScrollBars {
    id: ElementId,
    area: AnyElement,
    down: Option<ScrollHandle>,
    sideways: Option<ScrollHandle>,
    outside: f32,
}

/// `area` scrolls with these handles. For a table, the rows scroll down inside
/// an area that scrolls sideways; both bars stay at the edges of that area.
pub(crate) fn scroll_bars(
    id: impl Into<ElementId>,
    area: impl IntoElement,
    down: Option<&ScrollHandle>,
    sideways: Option<&ScrollHandle>,
) -> ScrollBars {
    ScrollBars {
        id: id.into(),
        area: area.into_any_element(),
        down: down.cloned(),
        sideways: sideways.cloned(),
        outside: 0.0,
    }
}

impl ScrollBars {
    /// Moves the bars out of the area, into free space around it.
    pub(crate) fn outside(mut self, by: f32) -> Self {
        self.outside = by;
        self
    }

    fn bars(&self, window: &mut Window) -> Vec<Bar> {
        if MODE.get() == ScrollBarMode::Hidden {
            return Vec::new();
        }
        let scrolled = |scroll: &ScrollHandle, axis| Scrolled {
            view: scroll.bounds().size.along(axis).as_f32(),
            hidden: scroll.max_offset().along(axis).as_f32(),
            at: -scroll.offset().along(axis).as_f32(),
        };
        let shown = |scroll: &Option<ScrollHandle>, axis| {
            let scroll = scroll.clone()?;
            let scrolled = scrolled(&scroll, axis);
            (scrolled.hidden >= 1.0).then_some((scroll, scrolled))
        };
        let down = shown(&self.down, Axis::Vertical);
        let sideways = shown(&self.sideways, Axis::Horizontal);
        // The edges on screen. A table can be wider than what shows it.
        let edges = self.sideways.as_ref().or(self.down.as_ref());
        let Some(edges) = edges.map(ScrollHandle::bounds) else {
            return Vec::new();
        };
        let strip = |across: Pixels| STRIP.min(across.as_f32() / 5.0);
        // Where both bars meet, neither has a handle.
        let corner = if down.is_some() && sideways.is_some() {
            STRIP
        } else {
            0.0
        };
        let mut bars = Vec::new();
        for (axis, shown) in [(Axis::Vertical, down), (Axis::Horizontal, sideways)] {
            let Some((scroll, scrolled)) = shown else {
                continue;
            };
            let view = scroll.bounds();
            let strip = strip(edges.size.along(axis.invert()));
            let start = view.origin.along(axis).as_f32();
            let length = scrolled.view - corner;
            let outer = edges.bottom_right().along(axis.invert()).as_f32() + self.outside;
            let bounds = match axis {
                Axis::Vertical => Bounds::new(
                    point(px(outer - strip), px(start)),
                    size(px(strip), px(length)),
                ),
                Axis::Horizontal => Bounds::new(
                    point(px(start), px(outer - strip)),
                    size(px(length), px(strip)),
                ),
            };
            let track = (start + GAP, length - 2.0 * GAP);
            if scrolled.handle(track.1).is_none() {
                continue;
            }
            bars.push(Bar {
                axis,
                scroll,
                scrolled,
                track,
                strip: bounds,
                hitbox: window.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll),
            });
        }
        bars
    }
}

impl Element for ScrollBars {
    type RequestLayoutState = ();
    type PrepaintState = Vec<Bar>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.area.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<Bar> {
        // This also brings the scroll handles up to date.
        self.area.prepaint(window, cx);
        self.bars(window)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        bars: &mut Vec<Bar>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.area.paint(window, cx);
        let Some(id) = id else {
            return;
        };
        let pointer: Rc<Cell<Pointer>> = window.with_element_state(id, |state, _| {
            let state: Rc<Cell<Pointer>> = state.unwrap_or_default();
            (state.clone(), state)
        });
        if bars.is_empty() {
            pointer.take();
            return;
        }
        let now = pointer.get();
        for bar in bars.iter() {
            let held = now.held.is_some_and(|(axis, _)| axis == bar.axis);
            let over = now.held.is_none() && now.over == Some(bar.axis);
            bar.paint(held || over || MODE.get() == ScrollBarMode::Wide, window);
        }
        listen(std::mem::take(bars), &pointer, window);
    }
}

fn listen(bars: Vec<Bar>, pointer: &Rc<Cell<Pointer>>, window: &mut Window) {
    let view = window.current_view();
    let bars: Rc<[Bar]> = bars.into();
    let change = {
        let pointer = pointer.clone();
        move |next: Pointer, cx: &mut App| {
            if pointer.replace(next) != next {
                cx.notify(view);
            }
        }
    };

    window.on_mouse_event({
        let (bars, pointer, change) = (bars.clone(), pointer.clone(), change.clone());
        move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                return;
            }
            let Some(bar) = bars.iter().find(|bar| bar.hitbox.is_hovered(window)) else {
                return;
            };
            cx.stop_propagation();
            match bar.scrolled.press(bar.track.1, bar.along(event.position)) {
                Some(Press::Hold(from)) => {
                    let held = Some((bar.axis, from));
                    change(
                        Pointer {
                            held,
                            ..pointer.get()
                        },
                        cx,
                    );
                }
                Some(Press::Page(at)) => {
                    bar.scroll_to(at);
                    cx.notify(view);
                }
                None => {}
            }
        }
    });

    // Before anything else, so nothing under the pointer reacts to a drag.
    window.on_mouse_event({
        let (pointer, change) = (pointer.clone(), change.clone());
        move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            if let Some((axis, from)) = pointer.get().held
                && event.pressed_button == Some(MouseButton::Left)
                && let Some(bar) = bars.iter().find(|bar| bar.axis == axis)
            {
                let start = bar.along(event.position) - from;
                bar.scroll_to(bar.scrolled.dragged(bar.track.1, start));
                cx.stop_propagation();
                cx.notify(view);
                return;
            }
            let over = bars.iter().find(|bar| bar.hitbox.is_hovered(window));
            let over = over.map(|bar| bar.axis);
            change(Pointer { over, held: None }, cx);
        }
    });

    window.on_mouse_event({
        let (pointer, change) = (pointer.clone(), change.clone());
        move |_: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture {
                change(
                    Pointer {
                        held: None,
                        ..pointer.get()
                    },
                    cx,
                );
            }
        }
    });

    let pointer = pointer.clone();
    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
            change(
                Pointer {
                    over: None,
                    ..pointer.get()
                },
                cx,
            );
        }
    });
}

/// An area that remembers its place for as long as it is shown.
#[derive(IntoElement)]
pub(crate) struct ScrollArea {
    id: &'static str,
    area: Stateful<gpui::Div>,
    axis: Axis,
}

pub(crate) fn scroll_area(id: &'static str, axis: Axis, area: Stateful<gpui::Div>) -> ScrollArea {
    ScrollArea { id, area, axis }
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let place = window.use_keyed_state(self.id, cx, |_, _| ScrollHandle::new());
        let place = place.read(cx).clone();
        let area = self.area.track_scroll(&place);
        let (down, sideways) = match self.axis {
            Axis::Vertical => (Some(&place), None),
            Axis::Horizontal => (None, Some(&place)),
        };
        scroll_bars(self.id, area, down, sideways)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scrolled(view: f32, hidden: f32, at: f32) -> Scrolled {
        Scrolled { view, hidden, at }
    }

    #[test]
    fn the_handle_shows_how_much_there_is_and_where_you_are() {
        let handle = |at| scrolled(400.0, 1200.0, at).handle(400.0).unwrap();
        for (at, start) in [(0.0, 0.0), (600.0, 150.0), (1200.0, 300.0)] {
            let length = 100.0;
            assert_eq!(handle(at), Handle { start, length });
        }
        // A list can get shorter before its place is corrected.
        assert_eq!(handle(5000.0).start, 300.0);
    }

    #[test]
    fn there_is_no_handle_when_everything_fits() {
        assert_eq!(scrolled(400.0, 0.0, 0.0).handle(400.0), None);
        assert_eq!(scrolled(400.0, 0.4, 0.0).handle(400.0), None, "rounding");
        assert_eq!(scrolled(0.0, 900.0, 0.0).handle(0.0), None);
        assert_eq!(scrolled(20.0, 900.0, 0.0).handle(10.0), None, "no room");
    }

    #[test]
    fn a_long_list_keeps_a_handle_that_can_be_grabbed() {
        let long = |at| scrolled(400.0, 99_600.0, at).handle(400.0).unwrap();
        assert_eq!(long(0.0).length, SHORTEST);
        let end = long(99_600.0);
        assert_eq!(end.start + end.length, 400.0, "it still reaches the end");
    }

    #[test]
    fn dragging_moves_the_handle_with_the_pointer() {
        for (view, hidden) in [(400.0, 1200.0), (400.0, 99_600.0), (150.0, 30.0)] {
            let mut list = scrolled(view, hidden, 0.0);
            let room = view - list.handle(view).unwrap().length;
            for part in [0.0, 0.25, 0.8, 1.0] {
                list.at = list.dragged(view, room * part);
                let start = list.handle(view).unwrap().start;
                assert!((start - room * part).abs() < 0.01, "{start} at {part}");
            }
            assert_eq!(list.dragged(view, -50.0), 0.0);
            assert_eq!(list.dragged(view, room + 50.0), hidden);
        }
    }

    #[test]
    fn a_press_holds_the_handle_or_moves_one_page() {
        let list = scrolled(400.0, 1200.0, 600.0);
        assert_eq!(list.press(400.0, 160.0), Some(Press::Hold(10.0)));
        assert_eq!(list.press(400.0, 20.0), Some(Press::Page(200.0)));
        assert_eq!(list.press(400.0, 390.0), Some(Press::Page(1000.0)));
        let near_end = scrolled(400.0, 1200.0, 1100.0);
        assert_eq!(near_end.press(400.0, 399.0), Some(Press::Page(1200.0)));
        let near_start = scrolled(400.0, 1200.0, 100.0);
        assert_eq!(near_start.press(400.0, 1.0), Some(Press::Page(0.0)));
        assert_eq!(scrolled(400.0, 0.0, 0.0).press(400.0, 1.0), None);
    }

    #[test]
    fn the_choice_is_kept_and_unknown_ones_are_automatic() {
        for bars in ScrollBarMode::ALL {
            assert_eq!(ScrollBarMode::from_pref(bars.pref_value()), bars);
        }
        assert_eq!(ScrollBarMode::from_pref("huge"), ScrollBarMode::Automatic);
    }
}
