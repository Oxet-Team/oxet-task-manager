//! The right-click menu of a process, and the choices that open beside it.

use std::time::Duration;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Point,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use tm_core::{Area, CommandTarget, GroupBy, KeyAction, ProcessTarget, own_command_id, part};

use crate::customize::{PANEL_WIDTH, backdrop, customize_row, popup_row};
use crate::priority::{PriorityMenu, priority_rows};
use crate::process_groups::{group_rows, next_group};
use crate::process_parts::{MenuRow, menu_item_available, menu_rows};
use crate::theme::{MENU_LIT, rgb};
use crate::{DIM, MenuSource, MenuState, ModalState, SpikeApp, TEXT};

const WIDTH: f32 = 230.0;
const ITEM_HEIGHT: f32 = 30.0;
const DIVIDER_HEIGHT: f32 = 9.0;
/// The border and the space above the first item.
const EDGE: f32 = 5.0;

/// Pointing at an item with an arrow opens it after this.
const OPEN_AFTER: Duration = Duration::from_millis(150);
/// The way to the choices often crosses other items, so they stay a bit longer.
const CLOSE_AFTER: Duration = Duration::from_millis(350);

/// Choices that are open beside the menu.
#[derive(Clone)]
pub(crate) enum Submenu {
    Priority(PriorityMenu),
    /// The choice the arrow keys are on.
    GroupBy(Option<usize>),
}

impl Submenu {
    fn id(&self) -> &'static str {
        match self {
            Self::Priority(_) => "priority",
            Self::GroupBy(_) => "group_by",
        }
    }

    /// Someone who opens it with the keyboard starts at the current choice.
    fn start_at_current(&mut self, by: GroupBy) {
        match self {
            Self::Priority(choices) => choices.start_at_current(),
            Self::GroupBy(row) => *row = GroupBy::ALL.iter().position(|choice| *choice == by),
        }
    }
}

fn opens_submenu(id: &str) -> bool {
    matches!(id, "priority" | "group_by")
}

/// What pointing at an item does to the choices that are `open` now: what is
/// open afterwards, and how long that takes. None if nothing changes.
fn hovered(open: Option<&str>, id: &'static str) -> Option<(Option<&'static str>, Duration)> {
    let wanted = opens_submenu(id).then_some(id);
    match open {
        _ if open == wanted => None,
        None => Some((wanted, OPEN_AFTER)),
        Some(_) => Some((wanted, CLOSE_AFTER)),
    }
}

/// The item after a key press.
fn next_item(
    items: &[&'static str],
    current: Option<&'static str>,
    down: bool,
) -> Option<&'static str> {
    let last = items.len().checked_sub(1)?;
    let at = items.iter().position(|item| Some(*item) == current);
    let next = match (at, down) {
        (None, true) => 0,
        (None, false) => last,
        (Some(at), true) => (at + 1) % items.len(),
        (Some(at), false) => (at + last) % items.len(),
    };
    Some(items[next])
}

fn row_height(row: &MenuRow) -> f32 {
    match row {
        MenuRow::Item(_) => ITEM_HEIGHT,
        MenuRow::Divider => DIVIDER_HEIGHT,
    }
}

fn menu_height(rows: &[MenuRow]) -> f32 {
    // An empty menu still offers Customize.
    let items: f32 = rows.iter().map(row_height).sum();
    items.max(ITEM_HEIGHT) + 2.0 * EDGE
}

/// Where the choices go: their first row beside the item, on the right if
/// there is room and on the left if not.
fn beside(menu: (f32, f32), item: f32, height: f32, window: (f32, f32)) -> (f32, f32) {
    // A little on top of the menu, so there is no gap to fall into.
    const OVERLAP: f32 = 3.0;
    let (left, top) = menu;
    let right = left + WIDTH - OVERLAP;
    let x = if right + PANEL_WIDTH + 8.0 <= window.0 {
        right
    } else {
        (left - PANEL_WIDTH + OVERLAP).max(8.0)
    };
    let max_y = (window.1 - height - 8.0).max(8.0);
    (x, (top + item).clamp(8.0, max_y))
}

impl MenuState {
    fn area(&self) -> Area {
        match self.source {
            MenuSource::Processes => Area::Menu,
            MenuSource::Details => Area::DetailsMenu,
        }
    }

    fn enabled(&self, id: &str) -> bool {
        match id {
            "select_parent" => self.has_parent,
            "open_location" => self.process.executable_path.is_some(),
            _ => true,
        }
    }

    fn label(&self, id: &'static str) -> &'static str {
        match id {
            "expand" if self.expanded => "Collapse",
            "expand" => "Expand",
            "efficiency" if !self.efficiency_enabled => "Turn off efficiency mode",
            _ => part(self.area(), id).map_or("", |part| part.label),
        }
    }
}

impl SpikeApp {
    fn process_menu_rows(&self, menu: &MenuState) -> Vec<MenuRow> {
        let content = &self.layouts.active().content;
        let shown = content.visible(menu.area());
        let ids: Vec<&'static str> = shown.iter().map(|part| part.id).collect();
        menu_rows(&ids, |id| {
            menu_item_available(id, menu.has_children, content)
        })
    }

    fn show_submenu(&mut self, id: Option<&'static str>, cx: &mut Context<Self>) {
        self.menu_wait = None;
        let permanent = self.permanent();
        let Some(menu) = &mut self.menu else {
            return;
        };
        if menu.submenu.as_ref().map(Submenu::id) == id {
            return;
        }
        menu.submenu = match id {
            Some("priority") => Some(Submenu::Priority(PriorityMenu::new(
                &menu.process,
                menu.targets.clone(),
                Point::default(),
                &permanent,
            ))),
            Some("group_by") => Some(Submenu::GroupBy(None)),
            _ => None,
        };
        cx.notify();
    }

    /// The pointer came to an item or left it.
    fn hover_menu_item(&mut self, id: &'static str, inside: bool, cx: &mut Context<Self>) {
        if !inside {
            // Leaving does nothing yet, but a wait for this item is over.
            if self.menu_wait.as_ref().is_some_and(|(of, _)| *of == id) {
                self.menu_wait = None;
            }
            return;
        }
        let Some(menu) = &mut self.menu else {
            return;
        };
        if menu.row.take().is_some() {
            cx.notify();
        }
        let open = menu.submenu.as_ref().map(Submenu::id);
        self.menu_wait = hovered(open, id).map(|(wanted, time)| {
            let wait = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(time).await;
                let _ = this.update(cx, |this, cx| this.show_submenu(wanted, cx));
            });
            (id, wait)
        });
    }

    fn run_menu_item(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if opens_submenu(id) {
            self.show_submenu(Some(id), cx);
            return;
        }
        let Some(menu) = self.menu.take() else {
            return;
        };
        cx.notify();
        let action = match id {
            "expand" => return self.toggle_group(menu.group_root, cx),
            "details" => {
                self.modal = ModalState::Details {
                    process: Box::new(menu.process),
                };
                return window.focus(&self.focus, cx);
            }
            "end" => KeyAction::EndTask,
            "end_tree" => KeyAction::EndTree,
            "efficiency" => KeyAction::Efficiency,
            "open_in_details" => KeyAction::OpenInDetails,
            "select_parent" => KeyAction::SelectParent,
            "open_location" => KeyAction::OpenLocation,
            "copy_details" => KeyAction::CopyDetails,
            _ => {
                let Some(command) = own_command_id(id) else {
                    return;
                };
                let target = CommandTarget {
                    path: menu.process.executable_path.clone(),
                    process: ProcessTarget {
                        key: menu.process.key,
                        name: menu.process.name,
                        efficiency_mode: menu.process.efficiency_mode,
                    },
                };
                return self.run_own(command, Some(target), window, cx);
            }
        };
        let target = (menu.process, menu.targets, menu.tree_targets);
        self.run_on(action, target, window, cx);
    }

    /// Keys while the menu of a process is open.
    pub(crate) fn handle_menu_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let by = self.group_by();
        let Some(rows) = self.menu.as_ref().map(|menu| self.process_menu_rows(menu)) else {
            return;
        };
        let Some(menu) = &mut self.menu else {
            return;
        };
        let down = key == "down";
        match (&mut menu.submenu, key) {
            (Some(open), "left" | "escape") => {
                menu.row = Some(open.id());
                menu.submenu = None;
            }
            (Some(Submenu::Priority(choices)), "down" | "up") => choices.step(down),
            (Some(Submenu::Priority(choices)), "enter") => {
                if let Some(picked) = choices.choice() {
                    self.pick_priority(picked, cx);
                }
            }
            (Some(Submenu::GroupBy(row)), "down" | "up") => {
                *row = Some(next_group(*row, by, down));
            }
            (Some(Submenu::GroupBy(Some(row))), "enter") => {
                let by = GroupBy::ALL[*row];
                self.set_group_by(by, cx);
            }
            (None, "down" | "up") => {
                let items: Vec<&'static str> = rows
                    .iter()
                    .filter_map(|row| match row {
                        MenuRow::Item(id) if menu.enabled(id) => Some(*id),
                        _ => None,
                    })
                    .collect();
                menu.row = next_item(&items, menu.row, down);
            }
            (None, "right" | "enter") if menu.row.is_some_and(opens_submenu) => {
                let id = menu.row;
                self.show_submenu(id, cx);
                if let Some(open) = self.menu.as_mut().and_then(|menu| menu.submenu.as_mut()) {
                    open.start_at_current(by);
                }
            }
            (None, "enter") => {
                if let Some(id) = menu.row {
                    self.run_menu_item(id, window, cx);
                }
            }
            (None, "escape") => self.menu = None,
            _ => return,
        }
        self.menu_wait = None;
        cx.notify();
    }

    fn close_process_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.menu_wait = None;
        cx.notify();
    }
}

fn card(id: &'static str, at: (f32, f32), width: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .absolute()
        .left(px(at.0))
        .top(px(at.1))
        .w(px(width))
        .occlude()
        .flex()
        .flex_col()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x2b2b2b))
        .text_color(rgb(TEXT))
}

/// The menu of a process with the choices beside it, kept inside the window.
pub(crate) fn process_menu(
    app: &SpikeApp,
    viewport: gpui::Size<gpui::Pixels>,
    cx: &mut Context<SpikeApp>,
) -> Vec<AnyElement> {
    let Some(menu) = &app.menu else {
        return Vec::new();
    };
    let rows = app.process_menu_rows(menu);
    let window = (viewport.width.as_f32(), viewport.height.as_f32());
    let max_x = (window.0 - WIDTH - 10.0).max(8.0);
    let max_y = (window.1 - menu_height(&rows) - 8.0).max(8.0);
    let at = (
        menu.x.as_f32().clamp(8.0, max_x),
        menu.y.as_f32().clamp(8.0, max_y),
    );
    let open = menu.submenu.as_ref().map(Submenu::id);
    let mut element = card("process-menu", at, WIDTH);
    let mut submenu = None;
    let mut offset = 0.0;
    for row in &rows {
        element = element.child(match row {
            MenuRow::Divider => div()
                .h(px(1.0))
                .w_full()
                .bg(rgb(0x3a3a3a))
                .my_1()
                .into_any_element(),
            MenuRow::Item(id) => {
                if open == Some(*id) {
                    submenu = menu.submenu.as_ref().map(|choices| (choices, offset));
                }
                menu_item(id, menu, open == Some(*id) || menu.row == Some(*id), cx)
            }
        });
        offset += row_height(row);
    }
    if rows.is_empty() {
        // Everything is hidden, and this is the way to bring it back.
        element = element.child(customize_row(app, cx));
    }
    let submenu = submenu.map(|(choices, item)| {
        let rows = match choices {
            Submenu::Priority(choices) => priority_rows(choices, cx),
            Submenu::GroupBy(row) => group_rows(app, *row, cx),
        };
        let height = rows.len() as f32 * ITEM_HEIGHT + 2.0 * EDGE;
        card("submenu", beside(at, item, height, window), PANEL_WIDTH)
            .children(rows)
            .into_any_element()
    });
    let behind = backdrop("process-menu-backdrop", SpikeApp::close_process_menu, cx);
    [behind.into_any_element(), element.into_any_element()]
        .into_iter()
        .chain(submenu)
        .collect()
}

fn menu_item(
    id: &'static str,
    menu: &MenuState,
    lit: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let label = menu.label(id);
    let row = if menu.enabled(id) {
        popup_row(id)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.run_menu_item(id, window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(div().min_w(px(0.0)).truncate().child(label))
    } else {
        div()
            .id(id)
            .flex()
            .items_center()
            .h(px(ITEM_HEIGHT))
            .px_3()
            .text_color(rgb(DIM))
            .child(label)
    };
    let mut row = row
        .on_hover(cx.listener(move |this, inside, _, cx| this.hover_menu_item(id, *inside, cx)))
        .children(opens_submenu(id).then(|| div().text_color(rgb(DIM)).child("›")));
    if lit {
        row = row.bg(rgb(MENU_LIT));
    }
    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointing_at_an_item_with_an_arrow_opens_it() {
        assert_eq!(
            hovered(None, "priority"),
            Some((Some("priority"), OPEN_AFTER))
        );
        assert_eq!(hovered(Some("priority"), "priority"), None);
        assert_eq!(hovered(None, "end"), None);
    }

    #[test]
    fn crossing_other_items_leaves_time_to_reach_the_choices() {
        assert_eq!(
            hovered(Some("priority"), "details"),
            Some((None, CLOSE_AFTER))
        );
        assert_eq!(
            hovered(Some("priority"), "group_by"),
            Some((Some("group_by"), CLOSE_AFTER))
        );
    }

    #[test]
    fn arrow_keys_go_around_the_menu() {
        let items = ["end", "priority", "details"];
        assert_eq!(next_item(&items, None, true), Some("end"));
        assert_eq!(next_item(&items, None, false), Some("details"));
        assert_eq!(next_item(&items, Some("end"), true), Some("priority"));
        assert_eq!(next_item(&items, Some("details"), true), Some("end"));
        assert_eq!(next_item(&items, Some("end"), false), Some("details"));
        assert_eq!(next_item(&[], None, true), None);
    }

    #[test]
    fn choices_open_beside_the_item_and_inside_the_window() {
        let window = (1000.0, 700.0);
        // Touching the menu, with the first choice next to the item.
        let (x, y) = beside((100.0, 200.0), 90.0, 190.0, window);
        assert!(x < 100.0 + WIDTH && x > 100.0 + WIDTH - 10.0);
        assert_eq!(y, 290.0);
        // No room on the right.
        let (x, _) = beside((700.0, 200.0), 90.0, 190.0, window);
        assert!(x + PANEL_WIDTH > 700.0 && x + PANEL_WIDTH < 710.0);
        // No room below.
        let (_, y) = beside((100.0, 500.0), 150.0, 190.0, window);
        assert_eq!(y + 190.0, 692.0);
        // It fits on one side in the smallest window, wherever the menu is.
        for left in 8..(840 - WIDTH as i32 - 10) {
            let (x, _) = beside((left as f32, 8.0), 0.0, 190.0, (840.0, 580.0));
            assert!(x >= 8.0 && x + PANEL_WIDTH <= 832.0, "{left}");
            let covered = x + PANEL_WIDTH > left as f32 + 4.0 && x < left as f32 + WIDTH - 4.0;
            assert!(!covered, "{left}");
        }
    }

    #[test]
    fn every_item_of_a_process_menu_has_a_label() {
        let items = tm_core::catalog()
            .iter()
            .filter(|part| matches!(part.area, Area::Menu | Area::DetailsMenu));
        for part in items {
            assert!(!part.label.is_empty(), "{}", part.id);
        }
    }
}
