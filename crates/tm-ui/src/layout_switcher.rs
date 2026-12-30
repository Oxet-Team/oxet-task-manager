//! Layout switcher in its three positions, and the Layouts section of Settings.

use gpui::{
    AnyElement, AppContext, Axis, Context, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, div, px,
};
use tm_core::{LayoutSet, Side};

use crate::customize::customize_row;
use crate::layout_store::SwitcherPosition;
use crate::process_table::text_tooltip;
use crate::scroll_bar::scroll_area;
use crate::share::share_row;
use crate::tab_bar::{BarShape, bar_item, side_buttons, style_buttons};
use crate::theme::{MENU_LIT, ON_ACCENT, rgb};
use crate::{
    DIM, MUTED, ModalState, SpikeApp, TEXT, accent_button, flat_action_button, flat_button,
    menu_button, settings_row,
};

const MENU_WIDTH: f32 = 240.0;
const ROW_HEIGHT: f32 = 30.0;
const VISIBLE_LAYOUTS: usize = 10;

/// Open switcher menu, anchored where it was clicked.
#[derive(Clone, Copy)]
pub(crate) struct SwitcherMenu {
    x: Pixels,
    y: Pixels,
    upward: bool,
}

/// Element IDs built from layout IDs.
fn element_id(kind: &str, id: &str) -> SharedString {
    format!("{kind}-{id}").into()
}

fn reset_question(all: bool, layout: &str) -> String {
    if all {
        "Reset all settings, colors, keyboard shortcuts, Full, Simple and Gaming? Layouts you made are kept. This can't be undone."
            .to_string()
    } else {
        format!("Reset {layout} to its original form? This can't be undone.")
    }
}

fn layout_drop_index(order: &[&str], dragged: &str, target: &str) -> Option<usize> {
    if dragged == target || !order.contains(&dragged) {
        return None;
    }
    order.iter().position(|id| *id == target)
}

impl SpikeApp {
    pub(crate) fn switch_layout(&mut self, id: &str, cx: &mut Context<Self>) {
        self.switcher_menu = None;
        self.commit_name(cx);
        self.update_layouts(cx, |layouts| {
            layouts.switch(id);
        });
    }

    fn set_switcher(&mut self, position: SwitcherPosition, cx: &mut Context<Self>) {
        self.switcher = position;
        self.switcher_menu = None;
        self.persist_preferences(cx);
        cx.notify();
    }

    fn move_layout(&mut self, id: &str, to_index: usize, cx: &mut Context<Self>) {
        self.update_layouts(cx, |layouts| layouts.move_layout(id, to_index));
    }

    /// Open the switcher's menu. `bar` is the side of the tab bar it was opened
    /// from, so the menu does not cover its own button.
    fn open_switcher(&mut self, event: &MouseDownEvent, bar: Option<Side>, cx: &mut Context<Self>) {
        self.menu = None;
        let at = event.position;
        let above = |x: Pixels| SwitcherMenu {
            x,
            y: at.y - px(26.0),
            upward: true,
        };
        self.switcher_menu = Some(match bar {
            Some(Side::Left) => above(px(12.0)),
            // Kept inside the window when it is drawn.
            Some(Side::Right) => above(px(f32::MAX)),
            Some(Side::Bottom) => above(at.x - px(MENU_WIDTH / 2.0)),
            Some(Side::Top) | None => SwitcherMenu {
                x: at.x,
                y: at.y,
                upward: false,
            },
        });
        cx.notify();
    }

    pub(crate) fn confirm_reset(&mut self, all: bool, cx: &mut Context<Self>) {
        self.modal = ModalState::None;
        if all {
            self.reset_all_settings(cx);
        } else {
            self.reset_layout(cx);
        }
    }
}

/// Page title, with the switcher beside it when it lives there.
pub(crate) fn page_title(label: &str, switcher: Option<AnyElement>) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .child(
            div()
                .text_2xl()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT))
                .child(label.to_string()),
        )
        .children(switcher)
}

pub(crate) fn title_switcher(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Option<AnyElement> {
    if app.switcher != SwitcherPosition::Title {
        return None;
    }
    let name = app.layouts.active().name.clone();
    Some(
        div()
            .id("tm-switcher-title")
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .max_w(px(170.0))
            .h(px(28.0))
            .px_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(0x383838))
            .bg(rgb(0x282828))
            .text_sm()
            .text_color(rgb(TEXT))
            .cursor_pointer()
            .aria_label(format!("Layout: {name}"))
            .hover(|s| s.bg(rgb(0x303030)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| this.open_switcher(event, None, cx)),
            )
            .child(div().min_w(px(0.0)).truncate().child(name))
            .child(div().flex_shrink_0().text_color(rgb(MUTED)).child("▾"))
            .into_any_element(),
    )
}

/// The switcher as an entry of the tab bar.
pub(crate) fn bar_switcher(
    app: &SpikeApp,
    shape: BarShape,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    if app.switcher != SwitcherPosition::Sidebar {
        return None;
    }
    let label = format!("Layout: {}", app.layouts.active().name);
    let mut item = bar_item(shape, "tm-switcher-bar", "\u{E8A9}", label, false);
    if shape.text {
        let arrow = if shape.side == Side::Top {
            "▾"
        } else {
            "▴"
        };
        item = item
            .max_w(px(200.0))
            .child(div().flex_shrink_0().child(arrow));
    }
    Some(
        item.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event, _, cx| {
                this.open_switcher(event, Some(shape.side), cx);
            }),
        )
        .into_any_element(),
    )
}

/// One tab per layout, across the top of every page.
pub(crate) fn switcher_tabs(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Option<AnyElement> {
    if app.switcher != SwitcherPosition::Tabs {
        return None;
    }
    let active = &app.layouts.active().id;
    let mut tabs = div()
        .id("tm-switcher-tabs")
        .flex()
        .flex_row()
        .flex_1()
        .min_w(px(0.0))
        .overflow_x_scroll();
    for layout in app.layouts.layouts() {
        let id = layout.id.clone();
        let selected = layout.id == *active;
        tabs = tabs.child(
            div()
                .id(element_id("tm-layout-tab", &layout.id))
                .flex()
                .items_center()
                .flex_shrink_0()
                .max_w(px(180.0))
                .h(px(32.0))
                .px_4()
                .text_sm()
                .cursor_pointer()
                .aria_label(format!("Layout: {}", layout.name))
                .bg(rgb(if selected { 0x202020 } else { 0x171717 }))
                .text_color(rgb(if selected { TEXT } else { MUTED }))
                .hover(|s| s.bg(rgb(0x222222)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.switch_layout(&id, cx)),
                )
                .child(div().min_w(px(0.0)).truncate().child(layout.name.clone())),
        );
    }
    Some(
        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .h(px(32.0))
            .bg(rgb(0x171717))
            .child(scroll_area("tm-switcher-tabs-bar", Axis::Horizontal, tabs))
            .child(
                div()
                    .id("tm-layout-new")
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .size(px(32.0))
                    .cursor_pointer()
                    .text_color(rgb(MUTED))
                    .aria_label("New layout from this one")
                    .tooltip(text_tooltip("New layout from this one"))
                    .hover(|s| s.bg(rgb(0x222222)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.new_layout(window, cx)),
                    )
                    .child("+"),
            )
            .children((!app.customizing()).then(|| {
                div()
                    .id("tm-tabs-customize")
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .h(px(32.0))
                    .px_4()
                    .text_sm()
                    .cursor_pointer()
                    .text_color(rgb(MUTED))
                    .hover(|s| s.bg(rgb(0x222222)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.start_customizing(window, cx)),
                    )
                    .child("Customize")
            }))
            .into_any_element(),
    )
}

/// The switcher's menu, with a backdrop that closes it.
pub(crate) fn render_switcher_menu(
    app: &SpikeApp,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let menu = app.switcher_menu?;
    let layouts = app.layouts.layouts();
    let list_height = layouts.len().min(VISIBLE_LAYOUTS) as f32 * ROW_HEIGHT;
    let height = list_height + 2.0 * ROW_HEIGHT + 19.0;
    let top = if menu.upward {
        menu.y.as_f32() - height
    } else {
        menu.y.as_f32() + 8.0
    };
    let max_top = (viewport.height.as_f32() - height - 8.0).max(8.0);
    let max_left = (viewport.width.as_f32() - MENU_WIDTH - 8.0).max(8.0);

    let row = |id: SharedString| {
        div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_shrink_0()
            .h(px(ROW_HEIGHT))
            .px_3()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(MENU_LIT)))
    };
    let mut list = div()
        .id("tm-switcher-list")
        .flex()
        .flex_col()
        .h(px(list_height))
        .overflow_y_scroll();
    for layout in layouts {
        let id = layout.id.clone();
        let current = layout.id == app.layouts.active().id;
        list = list.child(
            row(element_id("tm-switch", &layout.id))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.switch_layout(&id, cx)),
                )
                .child(div().min_w(px(0.0)).truncate().child(layout.name.clone()))
                .children(current.then_some("✓")),
        );
    }
    let card = div()
        .id("tm-switcher-menu")
        .absolute()
        .left(px(menu.x.as_f32().clamp(8.0, max_left)))
        .top(px(top.clamp(8.0, max_top)))
        .w(px(MENU_WIDTH))
        .occlude()
        .flex()
        .flex_col()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x2b2b2b))
        .text_color(rgb(TEXT))
        .child(scroll_area("tm-switcher-bar", Axis::Vertical, list))
        .child(div().h(px(1.0)).w_full().bg(rgb(0x3a3a3a)).my_1())
        .child(
            row("tm-switch-new".into())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.new_layout(window, cx)),
                )
                .child("New layout from this one"),
        )
        .child(customize_row(app, cx));
    Some(
        div()
            .id("tm-switcher-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.switcher_menu = None;
                    cx.notify();
                }),
            )
            .child(card)
            .into_any_element(),
    )
}

/// A layout being dragged in Settings.
#[derive(Clone)]
struct DraggedLayout {
    id: String,
    name: String,
}

impl Render for DraggedLayout {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(rgb(0x2f6fb0))
            .text_color(rgb(ON_ACCENT))
            .text_sm()
            .child(self.name.clone())
    }
}

/// Rows of the Layouts section in Settings.
pub(crate) fn layouts_settings(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let mut positions = div().flex().flex_row().gap_1();
    for (position, id, label) in [
        (
            SwitcherPosition::Sidebar,
            "settings-switcher-sidebar",
            "With the tabs",
        ),
        (
            SwitcherPosition::Title,
            "settings-switcher-title",
            "Next to title",
        ),
        (
            SwitcherPosition::Tabs,
            "settings-switcher-tabs",
            "Tabs along the top",
        ),
    ] {
        positions = positions.child(flat_button(
            id,
            label,
            app.switcher == position,
            cx.listener(move |this, _, _, cx| this.set_switcher(position, cx)),
        ));
    }

    vec![
        layout_list(&app.layouts, cx),
        settings_row(
            "Customize current layout",
            "Hide, move and add back tabs, columns, toolbar buttons and menu items.",
            flat_action_button(
                "settings-customize",
                "Customize",
                true,
                cx.listener(|this, _, window, cx| this.start_customizing(window, cx)),
            ),
        ),
        share_row(app, cx),
        settings_row(
            "Tabs position",
            "Which side of the window the tabs are on, in the current layout.",
            side_buttons(app, cx),
        ),
        settings_row(
            "Tab style",
            "What each tab shows, in the current layout.",
            style_buttons(app, cx),
        ),
        settings_row(
            "Switcher position",
            "Where the layout switcher is shown, in every layout.",
            positions.into_any_element(),
        ),
        settings_row(
            "Built-in layouts",
            "Bring back Full, Simple or Gaming if you deleted them. Nothing else changes.",
            flat_action_button(
                "settings-restore-layouts",
                "Restore built-in layouts",
                true,
                cx.listener(|this, _, _, cx| {
                    let before = this.layouts.layouts().len();
                    this.update_layouts(cx, LayoutSet::restore_missing_built_ins);
                    let message = if this.layouts.layouts().len() == before {
                        "No built-in layout was missing."
                    } else {
                        "Built-in layouts restored."
                    };
                    this.show_notice(true, message, cx);
                }),
            ),
        ),
        settings_row(
            "Reset current layout",
            "Return the current layout to its original form, including hidden and moved parts. Also resets Details sorting.",
            reset_button("settings-reset-layout", "Reset layout", false, cx),
        ),
        settings_row(
            "Reset all settings",
            "Return settings and the built-in layouts to their original form. Layouts you made and the window position are kept.",
            reset_button("settings-reset-all", "Reset all settings", true, cx),
        ),
    ]
}

fn reset_button(
    id: &'static str,
    label: &'static str,
    all: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    flat_action_button(
        id,
        label,
        true,
        cx.listener(move |this, _, window, cx| {
            this.modal = ModalState::ConfirmReset { all };
            window.focus(&this.focus, cx);
            cx.notify();
        }),
    )
}

fn layout_list(layouts: &LayoutSet, cx: &mut Context<SpikeApp>) -> AnyElement {
    let count = layouts.layouts().len();
    let mut list = div()
        .flex()
        .flex_col()
        .gap_1()
        .py_4()
        .border_b_1()
        .border_color(rgb(0x2a2a2a));
    for (index, layout) in layouts.layouts().iter().enumerate() {
        let current = layout.id == layouts.active().id;
        let dragged = DraggedLayout {
            id: layout.id.clone(),
            name: layout.name.clone(),
        };
        let target = layout.id.clone();
        let use_id = layout.id.clone();
        let move_button = |kind: &str, glyph: &'static str, label: &str, to: Option<usize>| {
            let id = layout.id.clone();
            let mut button = div()
                .id(element_id(kind, &layout.id))
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.0))
                .rounded_md()
                .aria_label(format!("{label} {}", layout.name))
                .text_color(rgb(if to.is_some() { TEXT } else { 0x6f6f6f }))
                .child(glyph);
            if let Some(to) = to {
                button = button
                    .cursor_pointer()
                    .tooltip(text_tooltip(label.to_string()))
                    .hover(|s| s.bg(rgb(0x303030)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.move_layout(&id, to, cx);
                        }),
                    );
            }
            button
        };
        let up = move_button("layout-up", "↑", "Move up", index.checked_sub(1));
        let down = move_button(
            "layout-down",
            "↓",
            "Move down",
            (index + 1 < count).then_some(index + 1),
        );
        list = list.child(
            div()
                .id(element_id("layout-row", &layout.id))
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .h(px(36.0))
                .px_2()
                .rounded_md()
                .bg(rgb(0x202020))
                .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                .drag_over::<DraggedLayout>(|style, _, _, _| style.bg(rgb(0x223247)))
                .on_drop(cx.listener(move |this, dragged: &DraggedLayout, _, cx| {
                    let order: Vec<&str> = this
                        .layouts
                        .layouts()
                        .iter()
                        .map(|layout| layout.id.as_str())
                        .collect();
                    if let Some(index) = layout_drop_index(&order, &dragged.id, &target) {
                        this.move_layout(&dragged.id, index, cx);
                    }
                }))
                .child(div().text_color(rgb(DIM)).child("⠿"))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_sm()
                        .text_color(rgb(TEXT))
                        .child(layout.name.clone()),
                )
                .child(if current {
                    div()
                        .px_3()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("Current")
                        .into_any_element()
                } else {
                    div()
                        .id(element_id("layout-use", &layout.id))
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .text_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0x303030)))
                        .aria_label(format!("Use {}", layout.name))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.switch_layout(&use_id, cx);
                            }),
                        )
                        .child("Use")
                        .into_any_element()
                })
                .child(up)
                .child(down),
        );
    }
    list.into_any_element()
}

/// Confirmation for the two resets that Undo does not cover.
pub(crate) fn reset_dialog(all: bool, layout: &str, cx: &mut Context<SpikeApp>) -> AnyElement {
    div()
        .id("tm-reset-card")
        .occlude()
        .flex()
        .flex_col()
        .gap_4()
        .w(px(430.0))
        .p_5()
        .rounded_lg()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x2b2b2b))
        .child(
            div()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .child(if all {
                    "Reset all settings"
                } else {
                    "Reset layout"
                }),
        )
        .child(
            div()
                .text_color(rgb(MUTED))
                .child(reset_question(all, layout)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(menu_button(
                    "tm-reset-cancel",
                    "Cancel",
                    cx.listener(|this, _, _, cx| {
                        this.modal = ModalState::None;
                        cx.notify();
                    }),
                ))
                .child(accent_button(
                    "tm-reset-confirm",
                    "Reset",
                    cx.listener(move |this, _, _, cx| this.confirm_reset(all, cx)),
                )),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_questions_say_what_is_lost_and_what_is_kept() {
        assert_eq!(
            reset_question(false, "Gaming"),
            "Reset Gaming to its original form? This can't be undone."
        );
        assert_eq!(
            reset_question(true, "Gaming"),
            "Reset all settings, colors, keyboard shortcuts, Full, Simple and Gaming? Layouts you made are kept. This can't be undone."
        );
    }

    #[test]
    fn dropping_a_layout_puts_it_where_the_line_was() {
        // Dropping on a row puts the layout in that row's place.
        assert_eq!(layout_drop_index(&["a", "b", "c"], "a", "c"), Some(2));
        assert_eq!(layout_drop_index(&["a", "b", "c"], "c", "a"), Some(0));
        assert_eq!(layout_drop_index(&["a", "b", "c"], "b", "b"), None);
        assert_eq!(layout_drop_index(&["a", "b"], "gone", "a"), None);
    }
}
