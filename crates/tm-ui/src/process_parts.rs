//! Processes toolbar and context menu, drawn from the active layout, plus the
//! rules for tabs a layout hides.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled, div,
    px,
};
use tm_core::{AppCommand, Area, LayoutContent, NetworkAccess};

use crate::customize::{Flow, customize_row, editable, with_part_menu};
use crate::layout_switcher::{page_title, title_switcher};
use crate::theme::rgb;
use crate::{
    DIM, MUTED, MenuSource, MenuState, ModalState, SpikeApp, TEXT, View, flat_action_button,
    menu_item, menu_item_disabled, toolbar_button,
};

const MENU_WIDTH: f32 = 230.0;
const MENU_ITEM_HEIGHT: f32 = 30.0;
const MENU_DIVIDER_HEIGHT: f32 = 9.0;

/// The Details tab's own menu, which layouts do not change.
const DETAILS_MENU: [&str; 7] = [
    "end",
    "end_tree",
    "efficiency",
    "details",
    "open_in_details",
    "open_location",
    "copy_details",
];

pub(crate) fn tab_view(id: &str) -> Option<View> {
    match id {
        "processes" => Some(View::Processes),
        "performance" => Some(View::Performance),
        "details" => Some(View::Details),
        "services" => Some(View::Services),
        _ => None,
    }
}

/// Ctrl+number stays tied to the same tab, whatever the order.
const SHORTCUT_TABS: [&str; 4] = ["processes", "performance", "details", "services"];

pub(crate) fn shortcut_view(number: usize, content: &LayoutContent) -> Option<View> {
    let id = SHORTCUT_TABS.get(number.checked_sub(1)?)?;
    content.shows(Area::Tabs, id).then(|| tab_view(id))?
}

/// Shortcut hints for the tabs that are shown.
pub(crate) fn shortcut_hints(content: &LayoutContent) -> String {
    SHORTCUT_TABS
        .iter()
        .enumerate()
        .filter_map(|(index, id)| {
            let tab = tm_core::part(Area::Tabs, id)?;
            content
                .shows(Area::Tabs, id)
                .then(|| format!("Ctrl+{}  {}", index + 1, tab.label))
        })
        .collect::<Vec<_>>()
        .join("\n")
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

/// A search box the layout hides goes away again once it is empty.
pub(crate) fn search_keeps_focus(content: &LayoutContent, query: &str) -> bool {
    !query.is_empty() || content.shows(Area::Toolbar, "search")
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ToolbarState {
    pub paused: bool,
    /// Per-process network data still needs activation.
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
        "end" | "end_tree" | "efficiency" => 1,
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
    fn network_access(&self) -> (NetworkAccess, bool) {
        let (access, error) = self
            .snapshot
            .as_ref()
            .map(|snapshot| {
                let integration = &snapshot.system.integration;
                (integration.network_access, integration.network_error_code)
            })
            .unwrap_or((NetworkAccess::Unavailable, None));
        let inactive = match access {
            NetworkAccess::Active => false,
            NetworkAccess::Ready => error.is_some(),
            _ => true,
        };
        (access, inactive)
    }

    pub(crate) fn toolbar_state(&self) -> ToolbarState {
        ToolbarState {
            paused: self.paused,
            network_inactive: self.network_access().1,
            searching: self.query_focused || !self.query.is_empty(),
        }
    }
}

pub(crate) fn render_toolbar(
    app: &SpikeApp,
    two_rows: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let title = page_title("Processes", title_switcher(app, cx));
    if app.customizing() {
        return editable_toolbar(app, title, cx);
    }
    let ids = toolbar_ids(&app.layouts.active().content, &app.toolbar_state());
    let has_search = ids.contains(&"search");

    if two_rows {
        // Buttons wrap rather than run off the edge of a small window.
        let mut buttons = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .flex_1()
            .min_w(px(0.0))
            .justify_end()
            .items_center()
            .gap_2();
        for id in ids.into_iter().filter(|id| *id != "search") {
            let part = toolbar_part(app, id, cx);
            buttons = buttons.child(with_part_menu(Area::Toolbar, id, div().child(part), cx));
        }
        return div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_3()
            .px_4()
            .py_3()
            .bg(rgb(0x202020))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(title.flex_shrink_0())
                    .child(buttons),
            )
            .children(has_search.then(|| {
                let search = search_box(app, cx).w_full();
                with_part_menu(Area::Toolbar, "search", div().child(search), cx)
            }))
            .into_any_element();
    }

    let mut toolbar = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(64.0))
        .px_5()
        .flex_shrink_0()
        .bg(rgb(0x202020))
        .child(title);
    if !has_search {
        toolbar = toolbar.child(div().flex_1());
    }
    for id in ids {
        toolbar = toolbar.child(if id == "search" {
            let search = search_box(app, cx).w(px(310.0));
            div()
                .flex()
                .flex_1()
                .justify_center()
                .px_2()
                .child(with_part_menu(Area::Toolbar, id, div().child(search), cx))
                .into_any_element()
        } else {
            let part = toolbar_part(app, id, cx);
            with_part_menu(Area::Toolbar, id, div().child(part), cx).into_any_element()
        });
    }
    toolbar.into_any_element()
}

/// Every toolbar part of the layout as a movable chip, in its real order.
fn editable_toolbar(app: &SpikeApp, title: gpui::Div, cx: &mut Context<SpikeApp>) -> AnyElement {
    let mut toolbar = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .min_h(px(64.0))
        .px_5()
        .py_2()
        .flex_shrink_0()
        .bg(rgb(0x202020))
        .child(title)
        .child(div().flex_1());
    for spec in app.layouts.active().content.visible(Area::Toolbar) {
        let width = if spec.id == "search" { 220.0 } else { 0.0 };
        toolbar = toolbar.child(
            editable(app, spec, Flow::Row, spec.label.into_any_element(), cx)
                .h(px(32.0))
                .min_w(px(width)),
        );
    }
    toolbar.into_any_element()
}

fn toolbar_part(app: &SpikeApp, id: &str, cx: &mut Context<SpikeApp>) -> AnyElement {
    let has_selection = app.selected_row().is_some();
    match id {
        "run" => toolbar_button(
            "tm-run",
            "\u{E710}",
            "Run new task",
            true,
            cx.listener(|this, _, window, cx| this.open_run_dialog(window, cx)),
        )
        .into_any_element(),
        "end" => toolbar_button(
            "tm-end",
            "\u{E733}",
            "End task",
            has_selection,
            cx.listener(|this, _, window, cx| this.request_end_selected(window, cx)),
        )
        .into_any_element(),
        "efficiency" => toolbar_button(
            "tm-eff",
            "\u{F1E8}",
            "Efficiency mode",
            has_selection,
            cx.listener(|this, _, _, cx| this.toggle_selected_efficiency(cx)),
        )
        .into_any_element(),
        "pause" => toolbar_button(
            "tm-pause",
            if app.paused { "\u{E768}" } else { "\u{E769}" },
            if app.paused { "Resume" } else { "Pause" },
            true,
            cx.listener(|this, _, _, cx| {
                this.paused = !this.paused;
                cx.notify();
            }),
        )
        .into_any_element(),
        "network_activate" => {
            let access = app.network_access().0;
            let label = match access {
                NetworkAccess::NeedsSetup => "Network: activate",
                NetworkAccess::Ready => "Network: error",
                NetworkAccess::Unavailable => "Network unavailable",
                NetworkAccess::Active => "Network data",
            };
            let open_activation_modal = access == NetworkAccess::NeedsSetup;
            flat_action_button(
                "tm-network-setup",
                label,
                true,
                cx.listener(move |this, _, window, cx| {
                    if open_activation_modal {
                        this.modal = ModalState::NetworkActivation;
                        window.focus(&this.focus, cx);
                        cx.notify();
                    } else {
                        this.set_view(View::Settings, window, cx);
                    }
                }),
            )
            .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

fn search_box(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> gpui::Stateful<gpui::Div> {
    let empty = app.query.is_empty();
    let focused = app.query_focused;
    let text = if empty {
        "Type a name, publisher, or PID to search".to_string()
    } else {
        format!("{}{}", app.query, if focused { "|" } else { "" })
    };
    let mut search = div()
        .id("tm-search")
        .flex()
        .flex_row()
        .items_center()
        .h(px(32.0))
        .pl(px(12.0))
        .pr(px(6.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(if focused { 0x4c7fb8 } else { 0x383838 }))
        .bg(rgb(0x282828))
        .text_color(rgb(if empty { DIM } else { TEXT }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                this.query_focused = true;
                window.focus(&this.focus, cx);
                cx.notify();
            }),
        )
        .child(div().flex_1().min_w(px(0.0)).truncate().child(text));
    if !empty {
        search = search.child(
            div()
                .id("tm-search-clear")
                .ml(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .w(px(22.0))
                .h(px(22.0))
                .rounded_sm()
                .text_color(rgb(MUTED))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0x3a3a3a)).text_color(rgb(TEXT)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.query.clear();
                        this.query_focused = search_keeps_focus(&this.layouts.active().content, "");
                        this.rebuild_rows();
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }),
                )
                .child("×"),
        );
    }
    search
}

/// Context menu for a process, kept inside the window.
pub(crate) fn render_menu(
    app: &SpikeApp,
    menu: &MenuState,
    viewport: gpui::Size<gpui::Pixels>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let content = &app.layouts.active().content;
    let rows = match menu.source {
        MenuSource::Processes => {
            let ids: Vec<&'static str> = content
                .visible(Area::Menu)
                .iter()
                .map(|part| part.id)
                .collect();
            menu_rows(&ids, |id| {
                menu_item_available(id, menu.has_children, content)
            })
        }
        MenuSource::Details => menu_rows(&DETAILS_MENU, |_| true),
    };
    let can_customize = menu.source == MenuSource::Processes;
    let height: f32 = if can_customize { 49.0 } else { 10.0 }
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
    if can_customize {
        element = element
            .child(div().h(px(1.0)).w_full().bg(rgb(0x3a3a3a)).my_1())
            .child(customize_row(cx));
    }
    element.into_any_element()
}

fn menu_part(id: &str, menu: &MenuState, cx: &mut Context<SpikeApp>) -> AnyElement {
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
                    this.details_selected = Some(key);
                    this.details_query.clear();
                    this.set_view(View::Details, window, cx);
                }),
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
        _ => div().into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
                "|",
                "details",
                "open_in_details",
                "open_location",
                "copy_details"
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
        assert!(shortcut_view(3, &content).is_none());
        assert!(shortcut_view(1, &content) == Some(View::Processes));
        assert!(shortcut_view(9, &content).is_none());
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
        assert!(shortcut_view(1, &reordered) == Some(View::Processes));
    }

    #[test]
    fn a_cleared_search_box_goes_away_again_when_hidden() {
        let mut content = simple();
        assert!(search_keeps_focus(&content, ""));
        remove(&mut content, Area::Toolbar, "search");
        assert!(!search_keeps_focus(&content, ""));
        assert!(search_keeps_focus(&content, "fire"));
    }
}
