//! The tabs, on whichever side of the window the layout puts them.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, div, px,
};
use tm_core::{Area, PartSpec, Side, TabBar, TabStyle, part};

use crate::customize::{
    Flow, Zone, add_chip, customize_row, editable, popup, popup_row, with_part_menu, with_zone_menu,
};
use crate::keyboard::shortcut_hints;
use crate::layout_switcher::bar_switcher;
use crate::process_parts::tab_view;
use crate::process_table::text_tooltip;
use crate::scroll_bar::scroll_bars;
use crate::theme::rgb;
use crate::{DIM, MUTED, SpikeApp, TEXT, View, flat_button};

const WIDE: f32 = 196.0;
const NARROW: f32 = 58.0;
/// Height of the bar when it is on the top or bottom.
const TALL: f32 = 46.0;
/// Windows narrower than this get a narrow sidebar.
const SMALL_WINDOW: f32 = 1120.0;

/// What fits in the bar right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BarShape {
    pub side: Side,
    pub icons: bool,
    pub text: bool,
}

impl BarShape {
    pub(crate) fn new(bar: TabBar, window_width: f32) -> Self {
        let small = bar.side.is_vertical() && window_width < SMALL_WINDOW;
        let (icons, text) = match bar.style {
            TabStyle::IconsAndText => (true, !small),
            TabStyle::Icons => (true, false),
            TabStyle::Text => (false, true),
        };
        Self {
            side: bar.side,
            icons,
            text,
        }
    }

    /// A sidebar with room for the heading and shortcut hints.
    pub(crate) fn wide_sidebar(self) -> bool {
        self.side.is_vertical() && self.text
    }

    fn sidebar_width(self) -> f32 {
        if !self.side.is_vertical() {
            0.0
        } else if self.text {
            WIDE
        } else {
            NARROW
        }
    }

    /// Room left for the page.
    pub(crate) fn page_width(self, window_width: f32) -> f32 {
        window_width - self.sidebar_width()
    }

    /// Whether pages should use their small-window form.
    pub(crate) fn small_page(self, window_width: f32) -> bool {
        if self.side.is_vertical() {
            window_width < SMALL_WINDOW
        } else {
            window_width < SMALL_WINDOW - WIDE
        }
    }

    /// Space a notice in the bottom right corner has to leave free.
    pub(crate) fn corner_inset(self) -> (f32, f32) {
        match self.side {
            Side::Right => (self.sidebar_width(), 0.0),
            Side::Bottom => (0.0, TALL),
            Side::Left | Side::Top => (0.0, 0.0),
        }
    }

    /// Whether a part around the tabs is on screen in this shape.
    pub(crate) fn has_room_for(self, id: &str) -> bool {
        id == "logo" || self.wide_sidebar()
    }

    fn flow(self) -> Flow {
        if !self.side.is_vertical() {
            Flow::Row
        } else if self.text {
            Flow::Column
        } else {
            Flow::IconColumn
        }
    }
}

fn icon(glyph: &'static str) -> gpui::Div {
    div()
        .font_family("Segoe Fluent Icons")
        .text_lg()
        .child(glyph)
}

/// A clickable entry of the bar: a tab, the layout switcher, or Settings.
pub(crate) fn bar_item(
    shape: BarShape,
    id: &'static str,
    glyph: &'static str,
    label: String,
    active: bool,
) -> gpui::Stateful<gpui::Div> {
    let mut item = div()
        .id(id)
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .h(px(if shape.side.is_vertical() { 38.0 } else { 34.0 }))
        .flex_shrink_0()
        .cursor_pointer()
        .aria_label(label.clone())
        .bg(rgb(if active { 0x223248 } else { 0x171717 }))
        .text_color(rgb(if active { 0xdbeafe } else { MUTED }))
        .hover(|s| s.bg(rgb(0x222222)));
    if shape.side.is_vertical() {
        item = item.w_full();
    }
    if shape.icons {
        item = item.child(icon(glyph));
    }
    if shape.text {
        item.gap_3()
            .px(px(10.0))
            .child(div().flex_grow_1().min_w(px(0.0)).truncate().child(label))
    } else {
        item.justify_center()
            .px(px(if shape.side.is_vertical() { 0.0 } else { 12.0 }))
            .tooltip(text_tooltip(label))
    }
}

/// Element ID and icon of a tab.
pub(crate) fn tab_look(view: View) -> (&'static str, &'static str) {
    match view {
        View::Processes => ("tm-nav-processes", "\u{E8FD}"),
        View::Performance => ("tm-nav-performance", "\u{E9D2}"),
        View::Details => ("tm-nav-details", "\u{E8A5}"),
        View::Services => ("tm-nav-services", "\u{E90F}"),
        View::StartupApps => ("tm-nav-startup", "\u{EC4A}"),
        View::Users => ("tm-nav-users", "\u{E716}"),
        View::Settings => ("tm-nav-settings", "\u{E713}"),
    }
}

fn tab_item(
    app: &SpikeApp,
    shape: BarShape,
    tab: &'static PartSpec,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let target = tab_view(tab.id)?;
    let (id, glyph) = tab_look(target);
    let item = bar_item(shape, id, glyph, tab.label.to_string(), app.view == target)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| this.set_view(target, window, cx)),
        )
        .into_any_element();
    Some(bar_part(app, shape, tab, item, cx))
}

/// Make a part of the bar editable while customizing, and hideable with a
/// right-click otherwise.
fn bar_part(
    app: &SpikeApp,
    shape: BarShape,
    spec: &'static PartSpec,
    body: AnyElement,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    if app.customizing() {
        editable(app, spec, shape.flow(), body, cx)
            .flex_shrink_0()
            .into_any_element()
    } else {
        with_part_menu(
            app,
            spec.area,
            spec.id,
            div().flex_shrink_0().child(body),
            cx,
        )
        .into_any_element()
    }
}

fn logo(app: &SpikeApp, shape: BarShape) -> AnyElement {
    let badge = div()
        .children(app.logo_image())
        .size(px(32.0))
        .flex_shrink_0();
    if !shape.text {
        return div()
            .flex()
            .justify_center()
            .child(badge)
            .into_any_element();
    }
    let name = div()
        .text_sm()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(TEXT))
        .child("Oxet");
    let product = div().text_xs().text_color(rgb(DIM)).child("Task Manager");
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px(px(6.0))
        .child(badge)
        .child(
            div()
                .flex()
                .flex_col()
                .child(name)
                .children(shape.side.is_vertical().then_some(product)),
        )
        .into_any_element()
}

/// A part around the tabs, if the layout shows it and it fits.
fn extra(
    app: &SpikeApp,
    shape: BarShape,
    id: &str,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let content = &app.layouts.active().content;
    if !content.shows(Area::Bar, id) || !shape.has_room_for(id) {
        return None;
    }
    let spec = part(Area::Bar, id)?;
    let small_text = || div().px(px(8.0)).text_xs().text_color(rgb(DIM));
    let body = match id {
        "logo" => logo(app, shape),
        "label" => small_text().child("MONITOR").into_any_element(),
        _ => small_text()
            .child(shortcut_hints(&app.shortcuts, content))
            .into_any_element(),
    };
    Some(bar_part(app, shape, spec, body, cx))
}

pub(crate) fn render_tab_bar(
    app: &SpikeApp,
    shape: BarShape,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let content = &app.layouts.active().content;
    let mut tabs: Vec<AnyElement> = content
        .visible(Area::Tabs)
        .into_iter()
        .filter_map(|tab| tab_item(app, shape, tab, cx))
        .collect();
    let chip = add_chip(app, Zone::Area(Area::Tabs), cx);
    tabs.extend(chip.map(IntoElement::into_any_element));
    let settings = bar_item(
        shape,
        "tm-nav-settings",
        "\u{E713}",
        "Settings".to_string(),
        app.view == View::Settings,
    )
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(|this, _, window, cx| this.set_view(View::Settings, window, cx)),
    );
    let switcher = bar_switcher(app, shape, cx);
    let bar = div()
        .id("tm-tab-bar")
        .flex()
        .flex_shrink_0()
        .bg(rgb(0x171717))
        .border_color(rgb(0x343434));
    let bar = with_zone_menu(bar, Zone::Area(Area::Tabs), cx);

    if shape.side.is_vertical() {
        let tab_list = div()
            .id("tm-tabs")
            .track_scroll(&app.part_scrolls.tabs)
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap_2()
            .overflow_y_scroll()
            .children(tabs);
        let padding = if shape.text { 12.0 } else { 6.0 };
        let tab_list = scroll_bars("tm-tabs-bar", tab_list, Some(&app.part_scrolls.tabs), None)
            .outside(padding - 2.0);
        let bar = if shape.side == Side::Left {
            bar.border_r_1()
        } else {
            bar.border_l_1()
        };
        return bar
            .flex_col()
            .h_full()
            .w(px(shape.sidebar_width()))
            .py(px(14.0))
            .px(px(padding))
            .gap_2()
            .children(
                extra(app, shape, "logo", cx)
                    .map(|logo| div().flex_shrink_0().py(px(6.0)).mb_2().child(logo)),
            )
            .children(extra(app, shape, "label", cx))
            .child(tab_list)
            .children(extra(app, shape, "hints", cx))
            .child(
                div()
                    .h(px(1.0))
                    .w_full()
                    .flex_shrink_0()
                    .bg(rgb(0x2a2a2a))
                    .my_1(),
            )
            .children(switcher)
            .child(settings)
            .into_any_element();
    }

    // The tabs scroll; Settings stays where it can always be reached.
    let tab_list = div()
        .id("tm-tabs")
        .track_scroll(&app.part_scrolls.tabs)
        .flex()
        .flex_row()
        .flex_1()
        .min_w(px(0.0))
        .items_center()
        .gap_1()
        .overflow_x_scroll()
        .children(tabs);
    let tab_list =
        scroll_bars("tm-tabs-bar", tab_list, None, Some(&app.part_scrolls.tabs)).outside(5.0);
    let bar = if shape.side == Side::Top {
        bar.border_b_1()
    } else {
        bar.border_t_1()
    };
    bar.flex_row()
        .items_center()
        .w_full()
        .h(px(TALL))
        .px_3()
        .gap_2()
        .children(extra(app, shape, "logo", cx))
        .child(tab_list)
        .children(switcher)
        .child(settings)
        .into_any_element()
}

/// Next choice after the current one, starting over at the end.
pub(crate) fn next_of<T: Copy + PartialEq>(all: &[T], current: T) -> T {
    let index = all.iter().position(|choice| *choice == current);
    all[index.map_or(0, |index| (index + 1) % all.len())]
}

impl SpikeApp {
    pub(crate) fn tab_bar(&self) -> TabBar {
        self.layouts.active().content.tab_bar
    }

    /// Move or restyle the tabs. An undo step while customizing.
    pub(crate) fn set_tab_bar(&mut self, bar: TabBar, cx: &mut Context<Self>) {
        self.bar_menu = None;
        if self.customizing() {
            self.edit_layout(cx, |layouts| {
                layouts.set_tab_bar(bar);
                Ok(())
            });
        } else {
            self.update_layouts(cx, |layouts| layouts.set_tab_bar(bar));
        }
    }
}

/// Right-click menu of the bar itself.
pub(crate) fn bar_menu(
    app: &SpikeApp,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let at = app.bar_menu?;
    let bar = app.tab_bar();
    let choice = |label: &'static str, chosen: bool, next: TabBar, cx: &mut Context<SpikeApp>| {
        popup_row(label)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.set_tab_bar(next, cx)),
            )
            .child(label)
            .children(chosen.then_some("✓"))
    };
    let line = || div().h(px(1.0)).w_full().bg(rgb(0x3a3a3a)).my_1();
    let mut menu = div().id("tab-bar-menu").child(
        div()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(rgb(MUTED))
            .child("Tabs position"),
    );
    for side in Side::ALL {
        menu = menu.child(choice(
            side.label(),
            bar.side == side,
            TabBar { side, ..bar },
            cx,
        ));
    }
    menu = menu.child(line());
    for style in TabStyle::ALL {
        menu = menu.child(choice(
            style.label(),
            bar.style == style,
            TabBar { style, ..bar },
            cx,
        ));
    }
    menu = menu.child(line()).child(customize_row(app, cx));
    Some(popup(at, 294.0, viewport, menu, cx))
}

/// Buttons for Settings > Layouts.
pub(crate) fn side_buttons(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> AnyElement {
    let bar = app.tab_bar();
    let mut row = div().flex().flex_row().gap_1();
    for side in Side::ALL {
        row = row.child(flat_button(
            side.id(),
            side.label(),
            bar.side == side,
            cx.listener(move |this, _, _, cx| this.set_tab_bar(TabBar { side, ..bar }, cx)),
        ));
    }
    row.into_any_element()
}

pub(crate) fn style_buttons(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> AnyElement {
    let bar = app.tab_bar();
    let mut row = div().flex().flex_row().gap_1();
    for style in TabStyle::ALL {
        row = row.child(flat_button(
            style.id(),
            style.label(),
            bar.style == style,
            cx.listener(move |this, _, _, cx| this.set_tab_bar(TabBar { style, ..bar }, cx)),
        ));
    }
    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(side: Side, style: TabStyle, width: f32) -> BarShape {
        BarShape::new(TabBar { side, style }, width)
    }

    #[test]
    fn narrow_side_bars_show_icons_unless_text_only() {
        for side in [Side::Left, Side::Right] {
            let wide = shape(side, TabStyle::IconsAndText, 1280.0);
            assert!(wide.icons && wide.text && wide.wide_sidebar());
            let narrow = shape(side, TabStyle::IconsAndText, 840.0);
            assert!(narrow.icons && !narrow.text);
            let text = shape(side, TabStyle::Text, 840.0);
            assert!(!text.icons && text.text);
        }
        // A bar along the top has room for text in any window.
        assert!(shape(Side::Top, TabStyle::IconsAndText, 840.0).text);
        assert!(!shape(Side::Bottom, TabStyle::Icons, 1280.0).text);
    }

    #[test]
    fn the_page_gets_the_full_width_when_tabs_are_on_top() {
        let width = |side, style, window| shape(side, style, window).page_width(window);
        assert_eq!(width(Side::Left, TabStyle::IconsAndText, 1280.0), 1084.0);
        assert_eq!(width(Side::Right, TabStyle::Icons, 1280.0), 1222.0);
        assert_eq!(width(Side::Left, TabStyle::IconsAndText, 840.0), 782.0);
        for side in [Side::Top, Side::Bottom] {
            assert_eq!(width(side, TabStyle::IconsAndText, 840.0), 840.0);
        }
    }

    #[test]
    fn choices_go_round() {
        assert_eq!(next_of(&Side::ALL, Side::Left), Side::Right);
        assert_eq!(next_of(&Side::ALL, Side::Bottom), Side::Left);
    }
}
