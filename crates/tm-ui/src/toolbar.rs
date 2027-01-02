//! The row above each page: title, search and buttons. In a small window the
//! buttons show only their icon, so the search box keeps its place.

use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, px,
};
use tm_core::{Area, own_command_id};

use crate::customize::{Flow, Zone, add_chip, editable, with_part_menu, with_zone_menu};
use crate::own_commands::COMMAND_ICON;
use crate::process_table::text_tooltip;
use crate::theme::rgb;
use crate::{MUTED, SpikeApp, TEXT, flat_action_button, flat_button, toolbar_button};

/// Page width that has room for the title, the search box and every label.
const ROOM_FOR_LABELS: f32 = 1060.0;
/// Width of the layout switcher when it is beside the title.
const TITLE_SWITCHER: f32 = 180.0;

pub(crate) fn icons_only(page_width: f32, switcher_in_title: bool) -> bool {
    let switcher = if switcher_in_title {
        TITLE_SWITCHER
    } else {
        0.0
    };
    page_width < ROOM_FOR_LABELS + switcher
}

/// Icon of a toolbar button, from Segoe Fluent Icons.
pub(crate) fn part_icon(area: Area, id: &str) -> Option<&'static str> {
    Some(match (area, id) {
        (Area::Toolbar, "run") => "\u{E710}",
        (Area::Toolbar, "end") => "\u{E733}",
        (Area::Toolbar, "efficiency") => "\u{F1E8}",
        (Area::Toolbar, "network_activate") => "\u{E774}",
        (Area::Toolbar, "preview") => "\u{E8A0}",
        (Area::Toolbar | Area::PerformanceToolbar, "pause") => "\u{E769}",
        (Area::ServicesToolbar, "start") => "\u{E768}",
        (Area::ServicesToolbar, "stop") => "\u{E71A}",
        (Area::ServicesToolbar, "restart") => "\u{E72C}",
        (Area::ServicesToolbar, "open") => "\u{E8A7}",
        (Area::StartupToolbar, "enable") => "\u{E73E}",
        (Area::StartupToolbar, "disable") => "\u{E711}",
        (Area::StartupToolbar, "open_location") => "\u{E838}",
        (Area::UsersToolbar, "disconnect") => "\u{E703}",
        (Area::UsersToolbar, "sign_out") => "\u{F3B1}",
        (Area::UsersToolbar, "end") => "\u{E733}",
        (Area::PerformanceToolbar, "tab_view") => "\u{E9D2}",
        (Area::PerformanceToolbar, "view_all") => "\u{E80A}",
        (Area::PerformanceToolbar, "all_adapters") => "\u{E839}",
        (_, id) if own_command_id(id).is_some() => COMMAND_ICON,
        _ => return None,
    })
}

/// How a toolbar button looks when there is room for its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonLook {
    /// Icon and label.
    Plain,
    /// Label in a frame.
    Framed,
    /// Label in a frame that shows whether it is on.
    Toggle(bool),
}

pub(crate) struct ToolButton {
    pub id: &'static str,
    pub icon: &'static str,
    pub label: &'static str,
    pub enabled: bool,
    pub look: ButtonLook,
}

/// A toolbar button, as only its icon when the page is narrow.
pub(crate) fn tool_button(
    app: &SpikeApp,
    button: ToolButton,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let ToolButton {
        id,
        icon,
        label,
        enabled,
        look,
    } = button;
    if app.icon_toolbar {
        return icon_button(button, handler);
    }
    match look {
        ButtonLook::Plain => toolbar_button(id, icon, label, enabled, handler).into_any_element(),
        ButtonLook::Framed => flat_action_button(id, label, enabled, handler),
        ButtonLook::Toggle(on) => flat_button(id, label, on, handler),
    }
}

fn icon_button(
    button: ToolButton,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on = button.look == ButtonLook::Toggle(true);
    let color = match button.look {
        _ if !button.enabled => 0x6f6f6f,
        ButtonLook::Toggle(true) => 0xdbeafe,
        ButtonLook::Toggle(false) => MUTED,
        _ => TEXT,
    };
    let mut element = div()
        .id(button.id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(32.0))
        .rounded_md()
        .bg(rgb(if on { 0x223247 } else { 0x202020 }))
        .text_color(rgb(color))
        .aria_label(button.label)
        .tooltip(text_tooltip(button.label))
        .child(icon_text(button.icon));
    if button.enabled {
        element = element
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0x303030)))
            .on_mouse_down(MouseButton::Left, handler);
    }
    element.into_any_element()
}

fn icon_text(icon: &'static str) -> gpui::Div {
    div().font_family("Segoe Fluent Icons").child(icon)
}

/// Title and parts in one row, in the layout's order. The search box takes the
/// room that is left.
pub(crate) fn toolbar_row(
    app: &SpikeApp,
    area: Area,
    title: gpui::Div,
    parts: Vec<(&'static str, AnyElement)>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let small = app.icon_toolbar;
    let mut row = div()
        .id("page-toolbar")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(if small { 4.0 } else { 8.0 }))
        .h(px(64.0))
        .px(px(if small { 16.0 } else { 20.0 }))
        .flex_shrink_0()
        .bg(rgb(0x202020))
        .child(title.flex_shrink_0());
    if !parts.iter().any(|(id, _)| *id == "search") {
        row = row.child(div().flex_1());
    }
    for (id, part) in parts {
        let part = div().child(part);
        row = row.child(if id == "search" {
            let width = if small { 900.0 } else { 420.0 };
            let part = with_part_menu(app, area, id, part.w_full().max_w(px(width)), cx);
            div()
                .flex()
                .flex_1()
                .min_w(px(0.0))
                .justify_center()
                .px_2()
                .child(part)
        } else {
            with_part_menu(app, area, id, part.flex_shrink_0(), cx)
        });
    }
    with_zone_menu(row, Zone::Area(area), cx).into_any_element()
}

/// Every toolbar part of an area as a movable chip, in its real order.
pub(crate) fn editable_toolbar(
    app: &SpikeApp,
    area: Area,
    title: gpui::Div,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let small = app.icon_toolbar;
    let parts = app.layouts.active().content.visible(area);
    let has_search = parts.iter().any(|part| part.id == "search");
    let mut toolbar = div()
        .id("page-toolbar")
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(if small { 6.0 } else { 8.0 }))
        .min_h(px(64.0))
        .px(px(if small { 16.0 } else { 20.0 }))
        .py_2()
        .flex_shrink_0()
        .bg(rgb(0x202020))
        .child(title);
    if !has_search {
        toolbar = toolbar.child(div().flex_1());
    }
    for spec in parts {
        let icon = part_icon(area, spec.id).filter(|_| small);
        let body = match icon {
            Some(icon) => icon_text(icon).into_any_element(),
            None => spec.label.into_any_element(),
        };
        let mut chip = editable(app, spec, Flow::Row, body, cx).h(px(32.0));
        if icon.is_some() {
            chip = chip.tooltip(text_tooltip(spec.label));
        }
        if spec.id == "search" {
            chip = chip.flex_1().min_w(px(120.0)).max_w(px(420.0));
        }
        toolbar = toolbar.child(chip);
    }
    let toolbar = toolbar.children(add_chip(app, Zone::Area(area), cx));
    with_zone_menu(toolbar, Zone::Area(area), cx).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::catalog;

    #[test]
    fn every_toolbar_button_has_an_icon_for_small_windows() {
        for part in catalog().iter().filter(|part| {
            matches!(
                part.area,
                Area::Toolbar
                    | Area::DetailsToolbar
                    | Area::ServicesToolbar
                    | Area::StartupToolbar
                    | Area::UsersToolbar
                    | Area::PerformanceToolbar
            )
        }) {
            // The search box and the process count are not buttons.
            let button = !matches!(part.id, "search" | "count");
            let icon = part_icon(part.area, part.id);
            assert_eq!(icon.is_some(), button, "{:?} {}", part.area, part.id);
        }
    }

    #[test]
    fn labels_go_before_the_search_box_has_to_move() {
        assert!(icons_only(782.0, false));
        assert!(!icons_only(1084.0, false));
        assert!(icons_only(1084.0, true));
        assert!(!icons_only(1280.0, true));
    }
}
