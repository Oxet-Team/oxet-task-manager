//! Startup apps, as the layout shows them.

use std::ops::Range;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, px, uniform_list,
};
use tm_core::{AppCommand, Area, PartSpec, StartupAppSnapshot, StartupStatus};

use crate::customize::{Zone, header_add_chip, with_zone_menu};
use crate::data_table::{
    HEADER_HEIGHT, page_columns, page_header, page_toolbar, table_card, table_width,
};
use crate::process_table::{column_style, text_tooltip};
use crate::search_box::SearchField;
use crate::theme::rgb;
use crate::toolbar::{ButtonLook, ToolButton, part_icon, tool_button};
use crate::{
    DIM, GREEN, MUTED, RestrictUniformListScroll, SELECTED_BG, SpikeApp, TABLE_BG, TEXT,
    detail_cell,
};

pub(crate) fn startup_value(id: &str, app: &StartupAppSnapshot) -> String {
    let or_dash = |value: &str| if value.is_empty() { "—" } else { value }.to_string();
    match id {
        "name" => or_dash(&app.name),
        "publisher" => or_dash(&app.publisher),
        "status" => app.status.label().to_string(),
        "source" => app.target.source.label().to_string(),
        "command" => or_dash(&app.command),
        _ => "—".to_string(),
    }
}

/// Whether the selected startup app can be enabled or disabled.
pub(crate) fn can_set_enabled(app: Option<&StartupAppSnapshot>, enabled: bool) -> bool {
    let Some(app) = app else {
        return false;
    };
    app.status.can_toggle() && app.status.is_enabled() != enabled
}

fn startup_button(app: &SpikeApp, id: &'static str, cx: &mut Context<SpikeApp>) -> AnyElement {
    let button = |element, label, enabled| ToolButton {
        id: element,
        icon: part_icon(Area::StartupToolbar, id).unwrap_or_default(),
        label,
        enabled,
        look: ButtonLook::Framed,
    };
    let selected = app.selected_startup_app();
    match id {
        "enable" => tool_button(
            app,
            button(
                "startup-enable",
                "Enable",
                can_set_enabled(selected.as_ref(), true),
            ),
            cx.listener(|this, _, _, cx| {
                if let Some(item) = this.selected_startup_app() {
                    this.set_startup_app_enabled(&item, true, cx);
                }
            }),
        ),
        "disable" => tool_button(
            app,
            button(
                "startup-disable",
                "Disable",
                can_set_enabled(selected.as_ref(), false),
            ),
            cx.listener(|this, _, _, cx| {
                if let Some(item) = this.selected_startup_app() {
                    this.set_startup_app_enabled(&item, false, cx);
                }
            }),
        ),
        "open_location" => {
            let enabled = selected
                .as_ref()
                .and_then(|item| item.executable_path.as_deref())
                .is_some();
            tool_button(
                app,
                button("startup-open-location", "Open file location", enabled),
                cx.listener(|this, _, _, cx| {
                    if let Some(item) = this.selected_startup_app()
                        && let Some(path) = item.executable_path
                    {
                        this.send_command(
                            AppCommand::OpenFileLocation {
                                display_name: item.name,
                                path,
                            },
                            cx,
                        );
                    }
                }),
            )
        }
        _ => div().into_any_element(),
    }
}

pub(crate) fn startup_view(
    app: &SpikeApp,
    available: f32,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let area = Area::StartupColumns;
    let toolbar = page_toolbar(
        app,
        "Startup apps",
        SearchField::StartupApps,
        startup_button,
        cx,
    );
    let apps = app.filtered_startup_apps();
    let columns = page_columns(&app.layouts.active().content, area);
    let columns_width: f32 = columns.iter().map(|(_, width)| width).sum();
    let table_width = table_width(
        columns_width + app.add_chip_room(Zone::Area(area)),
        available,
    );
    let header = page_header(
        app,
        area,
        &columns,
        table_width,
        Some(app.startup_sort),
        |this, column, cx| this.toggle_startup_sort(column, cx),
        cx,
    );

    let any = !apps.is_empty();
    let body = if apps.is_empty() {
        div()
            .flex()
            .justify_center()
            .pt(px(48.0))
            .text_color(rgb(DIM))
            .child(if app.startup_query.is_empty() {
                "No startup apps found."
            } else {
                "No startup apps match your search."
            })
            .into_any_element()
    } else {
        let selected = app.startup_selected.clone();
        let menu_open = app.menu.is_some() || app.popup_open();
        uniform_list(
            "startup-rows",
            apps.len(),
            cx.processor(move |_this, range: Range<usize>, _window, cx| {
                apps.get(range.clone())
                    .unwrap_or_default()
                    .iter()
                    .zip(range)
                    .map(|(item, index)| {
                        let is_selected = selected.as_ref() == Some(&item.target);
                        startup_row(
                            item,
                            index,
                            &columns,
                            table_width,
                            is_selected,
                            menu_open,
                            cx,
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&app.startup_scroll)
        .restrict_scroll_to_axis()
        .size_full()
        .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .child(toolbar)
        .child(table_card(
            "startup-scroll",
            table_width,
            &app.startup_h_scroll,
            any.then_some(&app.startup_scroll),
            header,
            body,
            header_add_chip(app, area, HEADER_HEIGHT, cx),
        ))
        .into_any_element()
}

fn startup_row(
    item: &StartupAppSnapshot,
    index: usize,
    columns: &[(&'static PartSpec, f32)],
    table_width: f32,
    selected: bool,
    menu_open: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let target = item.target.clone();
    let mut row = div()
        .id(("startup-row", index))
        .flex()
        .flex_row()
        .items_center()
        .h(px(32.0))
        .w(px(table_width))
        .flex_shrink_0()
        .bg(rgb(if selected { SELECTED_BG } else { TABLE_BG }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                if this.customizing() {
                    return;
                }
                this.startup_selected = Some(target.clone());
                this.set_search_focus(SearchField::StartupApps, false);
                cx.notify();
            }),
        );
    row = with_zone_menu(row, Zone::Area(Area::StartupColumns), cx);
    if !selected {
        row = row.hover(|style| style.bg(rgb(0x26282b)));
    }
    let status_color = match item.status {
        StartupStatus::Enabled | StartupStatus::EnabledByPolicy => GREEN,
        StartupStatus::Disabled => MUTED,
        StartupStatus::DisabledByPolicy => DIM,
    };
    for (column, width) in columns {
        let color = match column.id {
            _ if selected => TEXT,
            "name" => TEXT,
            "status" => status_color,
            _ => MUTED,
        };
        let value = startup_value(column.id, item);
        let cell = detail_cell(
            value,
            *width,
            column_style(Area::StartupColumns, column.id).align_right,
            color,
        );
        if column.id == "command" && !item.command.is_empty() && !menu_open {
            row = row.child(
                div()
                    .id(("startup-cmd", index))
                    .tooltip(text_tooltip(item.command.clone()))
                    .child(cell),
            );
        } else {
            row = row.child(cell);
        }
    }
    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::{StartupSource, StartupTarget, catalog};

    fn sample(status: StartupStatus) -> StartupAppSnapshot {
        StartupAppSnapshot {
            target: StartupTarget {
                source: StartupSource::CurrentUserRun,
                entry: "Discord".to_string(),
            },
            name: "Discord".to_string(),
            publisher: "Discord Inc.".to_string(),
            status,
            command: r#""C:\Discord\Discord.exe""#.to_string(),
            executable_path: Some(r"C:\Discord\Discord.exe".to_string()),
        }
    }

    #[test]
    fn every_startup_column_has_a_value() {
        let app = sample(StartupStatus::Enabled);
        for column in catalog()
            .iter()
            .filter(|part| part.area == Area::StartupColumns)
        {
            assert_ne!(startup_value(column.id, &app), "—", "{}", column.id);
        }
    }

    #[test]
    fn buttons_follow_status_and_respect_policy() {
        let enabled = sample(StartupStatus::Enabled);
        let disabled = sample(StartupStatus::Disabled);
        let policy = sample(StartupStatus::DisabledByPolicy);
        assert_eq!(
            [
                can_set_enabled(Some(&enabled), true),
                can_set_enabled(Some(&enabled), false),
            ],
            [false, true]
        );
        assert_eq!(
            [
                can_set_enabled(Some(&disabled), true),
                can_set_enabled(Some(&disabled), false),
            ],
            [true, false]
        );
        assert_eq!(
            [
                can_set_enabled(Some(&policy), true),
                can_set_enabled(Some(&policy), false),
            ],
            [false, false]
        );
    }
}
