//! Processes toolbar and context menu, drawn from the active layout, plus the
//! rules for tabs a layout hides.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled, div,
    px,
};
use tm_core::{
    AppCommand, Area, CommandTarget, LayoutContent, Page, ProcessTarget, own_command_id, part,
};

use crate::customize::{customize_row, popup_row};
use crate::layout_switcher::{page_title, title_switcher};
use crate::network_switch::NetworkSwitch;
use crate::own_commands::command_button;
use crate::search_box::{SearchField, search_box};
use crate::theme::rgb;
use crate::toolbar::{
    ButtonLook, ToolButton, editable_toolbar, part_icon, tool_button, toolbar_row,
};
use crate::{
    DIM, MenuSource, MenuState, ModalState, SpikeApp, TEXT, View, menu_item, menu_item_disabled,
};

const MENU_WIDTH: f32 = 230.0;
const MENU_ITEM_HEIGHT: f32 = 30.0;
const MENU_DIVIDER_HEIGHT: f32 = 9.0;

pub(crate) fn tab_view(id: &str) -> Option<View> {
    match id {
        "processes" => Some(View::Processes),
        "performance" => Some(View::Performance),
        "details" => Some(View::Details),
        "services" => Some(View::Services),
        _ => None,
    }
}

/// The view of a page, if the layout shows its tab.
pub(crate) fn shown_tab(page: Page, content: &LayoutContent) -> Option<View> {
    content
        .shows(Area::Tabs, page.tab())
        .then(|| tab_view(page.tab()))?
}

/// Leave a page the layout does not show. Settings is always available.
pub(crate) fn view_after_layout_change(current: View, content: &LayoutContent) -> View {
    let tabs: Vec<View> = content
        .visible(Area::Tabs)
        .iter()
        .filter_map(|tab| tab_view(tab.id))
        .collect();
    if current == View::Settings || tabs.contains(&current) {
        return current;
    }
    tabs.first().copied().unwrap_or(View::Processes)
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ToolbarState {
    pub paused: bool,
    /// Network use per app is off or does not work.
    pub network_inactive: bool,
    /// The search box has text or focus.
    pub searching: bool,
}

/// Toolbar parts to draw. Resume and an active search always show, so nobody
/// is stuck with frozen numbers or an invisible filter.
pub(crate) fn toolbar_ids(content: &LayoutContent, state: &ToolbarState) -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = content
        .visible(Area::Toolbar)
        .iter()
        .map(|part| part.id)
        .filter(|id| {
            *id != "network_activate"
                || (state.network_inactive && content.shows(Area::Columns, "network"))
        })
        .collect();
    if state.searching && !ids.contains(&"search") {
        ids.insert(0, "search");
    }
    if state.paused && !ids.contains(&"pause") {
        ids.push("pause");
    }
    ids
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuRow {
    Item(&'static str),
    Divider,
}

fn menu_group(id: &str) -> u8 {
    match id {
        "expand" => 0,
        "end" | "end_tree" | "efficiency" | "priority" => 1,
        id if own_command_id(id).is_some() => 3,
        "group_by" => 4,
        _ => 2,
    }
}

/// Available items, with a divider wherever neighbors belong to different
/// groups.
pub(crate) fn menu_rows(ids: &[&'static str], available: impl Fn(&str) -> bool) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    let mut previous = None;
    for id in ids.iter().copied().filter(|id| available(id)) {
        let group = menu_group(id);
        if previous.is_some_and(|previous| previous != group) {
            rows.push(MenuRow::Divider);
        }
        rows.push(MenuRow::Item(id));
        previous = Some(group);
    }
    rows
}

pub(crate) fn menu_item_available(id: &str, has_children: bool, content: &LayoutContent) -> bool {
    match id {
        "expand" => has_children,
        "open_in_details" => content.shows(Area::Tabs, "details"),
        _ => true,
    }
}

impl SpikeApp {
    pub(crate) fn toolbar_state(&self) -> ToolbarState {
        ToolbarState {
            paused: self.paused,
            network_inactive: matches!(
                self.network_switch(),
                NetworkSwitch::Off { .. } | NetworkSwitch::Failed(_)
            ),
            searching: self.searching(SearchField::Processes),
        }
    }
}

pub(crate) fn render_toolbar(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> AnyElement {
    let title = page_title("Processes", title_switcher(app, cx));
    if app.customizing() {
        return editable_toolbar(app, Area::Toolbar, title, cx);
    }
    let parts = toolbar_ids(&app.layouts.active().content, &app.toolbar_state())
        .into_iter()
        .map(|id| (id, toolbar_part(app, id, cx)))
        .collect();
    toolbar_row(app, Area::Toolbar, title, parts, cx)
}

fn toolbar_part(app: &SpikeApp, id: &'static str, cx: &mut Context<SpikeApp>) -> AnyElement {
    let has_selection = app.selected_row().is_some();
    let icon = part_icon(Area::Toolbar, id).unwrap_or_default();
    let plain = |id, label, enabled| ToolButton {
        id,
        icon,
        label,
        enabled,
        look: ButtonLook::Plain,
    };
    match id {
        "search" => search_box(app, SearchField::Processes, cx)
            .w_full()
            .into_any_element(),
        "run" => tool_button(
            app,
            plain("tm-run", "Run new task", true),
            cx.listener(|this, _, window, cx| this.open_run_dialog(window, cx)),
        ),
        "end" => tool_button(
            app,
            plain("tm-end", "End task", has_selection),
            cx.listener(|this, _, window, cx| this.request_end_selected(window, cx)),
        ),
        "efficiency" => tool_button(
            app,
            plain("tm-eff", "Efficiency mode", has_selection),
            cx.listener(|this, _, _, cx| this.toggle_selected_efficiency(cx)),
        ),
        "pause" => tool_button(
            app,
            ToolButton {
                icon: if app.paused { "\u{E768}" } else { icon },
                ..plain(
                    "tm-pause",
                    if app.paused { "Resume" } else { "Pause" },
                    true,
                )
            },
            cx.listener(|this, _, _, cx| {
                this.paused = !this.paused;
                cx.notify();
            }),
        ),
        "network_activate" => {
            let failed = matches!(app.network_switch(), NetworkSwitch::Failed(_));
            let label = if failed {
                "Network: error"
            } else {
                "Network: activate"
            };
            tool_button(
                app,
                ToolButton {
                    look: ButtonLook::Framed,
                    ..plain("tm-network-setup", label, true)
                },
                cx.listener(move |this, _, window, cx| {
                    if failed {
                        this.set_view(View::Settings, window, cx);
                    } else {
                        this.toggle_network(window, cx);
                    }
                }),
            )
        }
        _ => command_button(app, id, cx).unwrap_or_else(|| div().into_any_element()),
    }
}

/// Context menu for a process, kept inside the window.
pub(crate) fn render_menu(
    app: &SpikeApp,
    menu: &MenuState,
    viewport: gpui::Size<gpui::Pixels>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let content = &app.layouts.active().content;
    let area = match menu.source {
        MenuSource::Processes => Area::Menu,
        MenuSource::Details => Area::DetailsMenu,
    };
    let ids: Vec<&'static str> = content.visible(area).iter().map(|part| part.id).collect();
    let rows = menu_rows(&ids, |id| {
        menu_item_available(id, menu.has_children, content)
    });
    let height: f32 = 49.0
        + rows
            .iter()
            .map(|row| match row {
                MenuRow::Item(_) => MENU_ITEM_HEIGHT,
                MenuRow::Divider => MENU_DIVIDER_HEIGHT,
            })
            .sum::<f32>();
    let max_x = (viewport.width.as_f32() - MENU_WIDTH - 10.0).max(8.0);
    let max_y = (viewport.height.as_f32() - height - 8.0).max(8.0);
    let mut element = div()
        .id("spike-menu")
        .absolute()
        .left(px(menu.x.as_f32().clamp(8.0, max_x)))
        .top(px(menu.y.as_f32().clamp(8.0, max_y)))
        .w(px(MENU_WIDTH))
        .occlude()
        .flex()
        .flex_col()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x2b2b2b))
        .text_color(rgb(TEXT));
    for row in rows {
        element = element.child(match row {
            MenuRow::Divider => div()
                .h(px(1.0))
                .w_full()
                .bg(rgb(0x3a3a3a))
                .my_1()
                .into_any_element(),
            MenuRow::Item(id) => menu_part(id, menu, cx),
        });
    }
    if !ids.is_empty() {
        element = element.child(div().h(px(1.0)).w_full().bg(rgb(0x3a3a3a)).my_1());
    }
    element.child(customize_row(app, cx)).into_any_element()
}

/// An item that opens another menu.
fn submenu_row(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    popup_row(id)
        .child(label)
        .child(div().text_color(rgb(DIM)).child("›"))
}

fn menu_part(id: &'static str, menu: &MenuState, cx: &mut Context<SpikeApp>) -> AnyElement {
    match id {
        "expand" => {
            let root = menu.group_root;
            menu_item(
                "spike-menu-toggle",
                if menu.expanded { "Collapse" } else { "Expand" },
                cx.listener(move |this, _, _, cx| {
                    this.menu = None;
                    this.toggle_group(root, cx);
                }),
            )
            .into_any_element()
        }
        "end" => {
            let process = menu.process.clone();
            let targets = menu.targets.clone();
            menu_item(
                "tm-menu-end",
                "End task",
                cx.listener(move |this, _, window, cx| {
                    this.open_end_dialog(&process, targets.clone(), false, window, cx);
                }),
            )
            .into_any_element()
        }
        "end_tree" => {
            let process = menu.process.clone();
            let targets = menu.tree_targets.clone();
            menu_item(
                "tm-menu-end-tree",
                "End process tree",
                cx.listener(move |this, _, window, cx| {
                    this.open_end_dialog(&process, targets.clone(), true, window, cx);
                }),
            )
            .into_any_element()
        }
        "efficiency" => {
            let targets = menu.targets.clone();
            menu_item(
                "spike-menu-eff",
                if menu.efficiency_enabled {
                    "Efficiency mode"
                } else {
                    "Turn off efficiency mode"
                },
                cx.listener(move |this, _, _, cx| {
                    let enabled = !targets.iter().all(|target| target.efficiency_mode);
                    this.send_command(
                        AppCommand::SetEfficiencyMode {
                            targets: targets.clone(),
                            enabled,
                        },
                        cx,
                    );
                }),
            )
            .into_any_element()
        }
        "details" => {
            let process = menu.process.clone();
            menu_item(
                "tm-menu-details",
                "Details",
                cx.listener(move |this, _, window, cx| {
                    this.menu = None;
                    this.modal = ModalState::Details {
                        process: Box::new(process.clone()),
                    };
                    window.focus(&this.focus, cx);
                    cx.notify();
                }),
            )
            .into_any_element()
        }
        "open_in_details" => {
            let key = menu.process.key;
            menu_item(
                "tm-menu-open-details",
                "Open in Details",
                cx.listener(move |this, _, window, cx| {
                    this.menu = None;
                    this.show_in_details(key, window, cx);
                }),
            )
            .into_any_element()
        }
        "priority" => {
            let at = gpui::point(menu.x, menu.y);
            let process = menu.process.clone();
            let targets = menu.targets.clone();
            submenu_row("tm-menu-priority", "Priority")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.open_priority_menu(&process, targets.clone(), at, cx);
                        cx.stop_propagation();
                    }),
                )
                .into_any_element()
        }
        "select_parent" if !menu.has_parent => {
            menu_item_disabled("tm-menu-parent", "Select parent").into_any_element()
        }
        "select_parent" => {
            let process = menu.process.clone();
            menu_item(
                "tm-menu-parent",
                "Select parent",
                cx.listener(move |this, _, window, cx| this.select_parent(&process, window, cx)),
            )
            .into_any_element()
        }
        "open_location" => {
            let Some(path) = menu.path.clone() else {
                return menu_item_disabled("spike-menu-open", "Open file location")
                    .into_any_element();
            };
            let display_name = menu.display_name.clone();
            menu_item(
                "spike-menu-open",
                "Open file location",
                cx.listener(move |this, _, _, cx| {
                    this.send_command(
                        AppCommand::OpenFileLocation {
                            display_name: display_name.clone(),
                            path: path.clone(),
                        },
                        cx,
                    );
                }),
            )
            .into_any_element()
        }
        "group_by" => {
            let at = gpui::point(menu.x, menu.y);
            submenu_row("tm-menu-group-by", "Group by")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.open_group_menu(at, cx);
                        cx.stop_propagation();
                    }),
                )
                .into_any_element()
        }
        "copy_details" => {
            let details = menu.details.clone();
            menu_item(
                "spike-menu-copy",
                "Copy details",
                cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(details.clone()));
                    this.menu = None;
                    this.show_notice(true, "Process details copied to the clipboard.", cx);
                }),
            )
            .into_any_element()
        }
        _ => {
            let area = match menu.source {
                MenuSource::Processes => Area::Menu,
                MenuSource::Details => Area::DetailsMenu,
            };
            let (Some(command), Some(spec)) = (own_command_id(id), part(area, id)) else {
                return div().into_any_element();
            };
            let target = CommandTarget {
                process: ProcessTarget {
                    key: menu.process.key,
                    name: menu.process.name.clone(),
                    efficiency_mode: menu.process.efficiency_mode,
                },
                path: menu.path.clone(),
            };
            menu_item(
                id,
                spec.label,
                cx.listener(move |this, _, window, cx| {
                    this.run_own(command, Some(target.clone()), window, cx);
                }),
            )
            .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search_box::search_keeps_focus;
    use tm_core::BuiltIn;

    /// Item IDs in order, with `|` for dividers.
    fn shape(rows: &[MenuRow]) -> Vec<&'static str> {
        rows.iter()
            .map(|row| match row {
                MenuRow::Item(id) => *id,
                MenuRow::Divider => "|",
            })
            .collect()
    }

    fn remove(content: &mut LayoutContent, area: Area, id: &str) {
        content
            .lists
            .get_mut(&area)
            .unwrap()
            .retain(|shown| shown != id);
    }

    fn simple() -> LayoutContent {
        LayoutContent::built_in(BuiltIn::Simple)
    }

    #[test]
    fn commands_get_their_own_divider() {
        let ids = ["end", "copy_details", "command:a", "command:b"];
        assert_eq!(
            shape(&menu_rows(&ids, |_| true)),
            ["end", "|", "copy_details", "|", "command:a", "command:b"]
        );
    }

    #[test]
    fn dividers_never_double_or_sit_at_an_edge() {
        let all: Vec<&'static str> = LayoutContent::built_in(BuiltIn::Full)
            .visible(Area::Menu)
            .iter()
            .map(|part| part.id)
            .collect();
        assert_eq!(
            shape(&menu_rows(&all, |_| true)),
            [
                "expand",
                "|",
                "end",
                "end_tree",
                "efficiency",
                "priority",
                "|",
                "details",
                "open_in_details",
                "select_parent",
                "open_location",
                "copy_details",
                "|",
                "group_by"
            ]
        );
        assert_eq!(shape(&menu_rows(&["end"], |_| true)), ["end"]);
        assert_eq!(
            shape(&menu_rows(&["copy_details", "end", "details"], |_| true)),
            ["copy_details", "|", "end", "|", "details"]
        );
        // Unavailable items leave no divider behind.
        assert_eq!(
            shape(&menu_rows(&["expand", "end", "details"], |id| id == "end")),
            ["end"]
        );
        assert!(menu_rows(&[], |_| true).is_empty());
    }

    #[test]
    fn open_in_details_needs_the_details_tab() {
        assert!(!menu_item_available("open_in_details", true, &simple()));
        assert!(menu_item_available(
            "open_in_details",
            false,
            &LayoutContent::built_in(BuiltIn::Full)
        ));
        assert!(!menu_item_available("expand", false, &simple()));
        assert!(menu_item_available("expand", true, &simple()));
        assert!(menu_item_available("end", false, &simple()));
    }

    #[test]
    fn a_paused_app_always_offers_resume() {
        let running = toolbar_ids(&simple(), &ToolbarState::default());
        assert_eq!(running, ["search", "end"]);
        let paused = ToolbarState {
            paused: true,
            ..Default::default()
        };
        assert_eq!(toolbar_ids(&simple(), &paused), ["search", "end", "pause"]);
        let full = toolbar_ids(&LayoutContent::built_in(BuiltIn::Full), &paused);
        assert_eq!(full.iter().filter(|id| **id == "pause").count(), 1);
    }

    #[test]
    fn a_hidden_search_appears_while_searching() {
        let mut content = simple();
        remove(&mut content, Area::Toolbar, "search");
        assert_eq!(toolbar_ids(&content, &ToolbarState::default()), ["end"]);
        let searching = ToolbarState {
            searching: true,
            ..Default::default()
        };
        assert_eq!(toolbar_ids(&content, &searching), ["search", "end"]);
    }

    #[test]
    fn network_activation_needs_the_network_column() {
        let mut content = LayoutContent::built_in(BuiltIn::Full);
        let inactive = ToolbarState {
            network_inactive: true,
            ..Default::default()
        };
        let shown = |content: &LayoutContent, state: &ToolbarState| {
            toolbar_ids(content, state).contains(&"network_activate")
        };
        assert!(shown(&content, &inactive));
        assert!(!shown(&content, &ToolbarState::default()));
        remove(&mut content, Area::Columns, "network");
        assert!(!shown(&content, &inactive));
    }

    #[test]
    fn hidden_tabs_ignore_their_shortcut_and_are_left() {
        let content = simple();
        assert!(shown_tab(Page::Details, &content).is_none());
        assert!(shown_tab(Page::Processes, &content) == Some(View::Processes));
        assert!(view_after_layout_change(View::Details, &content) == View::Processes);
        assert!(view_after_layout_change(View::Settings, &content) == View::Settings);
        assert!(view_after_layout_change(View::Performance, &content) == View::Performance);
        let mut reordered = content;
        reordered.lists.insert(
            Area::Tabs,
            vec!["performance".to_string(), "processes".to_string()],
        );
        assert!(view_after_layout_change(View::Services, &reordered) == View::Performance);
        // Shortcuts belong to the tab, not its position.
        assert!(shown_tab(Page::Processes, &reordered) == Some(View::Processes));
    }

    #[test]
    fn a_cleared_search_box_goes_away_again_when_hidden() {
        let mut content = simple();
        assert!(search_keeps_focus(&content, SearchField::Processes, ""));
        remove(&mut content, Area::Toolbar, "search");
        assert!(!search_keeps_focus(&content, SearchField::Processes, ""));
        assert!(search_keeps_focus(&content, SearchField::Processes, "fire"));
    }
}
