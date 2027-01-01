//! Services, as the layout shows them.

use std::ops::Range;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled, div,
    px, uniform_list,
};
use tm_core::{AppCommand, Area, PartSpec, ServiceAction, ServiceSnapshot, ServiceState};

use crate::customize::{Zone, header_add_chip, with_zone_menu};
use crate::data_table::{
    HEADER_HEIGHT, page_columns, page_header, page_toolbar, table_card, table_width,
};
use crate::process_table::column_style;
use crate::search_box::SearchField;
use crate::theme::rgb;
use crate::toolbar::{ButtonLook, ToolButton, part_icon, tool_button};
use crate::{
    DIM, GREEN, MUTED, NETWORK_COLOR, RestrictUniformListScroll, SELECTED_BG, SpikeApp, TABLE_BG,
    TEXT, detail_cell,
};

pub(crate) fn service_value(id: &str, service: &ServiceSnapshot) -> String {
    let or_dash = |value: &str| if value.is_empty() { "-" } else { value }.to_string();
    match id {
        "name" => service.name.clone(),
        "pid" => service
            .pid
            .map_or_else(|| "-".to_string(), |pid| pid.to_string()),
        "description" => or_dash(&service.description),
        "status" => service.state.label().to_string(),
        "group" => or_dash(&service.group),
        _ => "-".to_string(),
    }
}

/// Whether an action makes sense for the selected service.
pub(crate) fn can_run(action: ServiceAction, service: Option<&ServiceSnapshot>) -> bool {
    let Some(service) = service else {
        return false;
    };
    let can_stop = service.state.is_running() && service.accepts_stop;
    match action {
        ServiceAction::Start => service.state.is_stopped(),
        ServiceAction::Stop => can_stop,
        ServiceAction::Restart => can_stop || service.state.is_stopped(),
    }
}

fn service_button(app: &SpikeApp, id: &'static str, cx: &mut Context<SpikeApp>) -> AnyElement {
    let button = |element, label, enabled| ToolButton {
        id: element,
        icon: part_icon(Area::ServicesToolbar, id).unwrap_or_default(),
        label,
        enabled,
        look: ButtonLook::Framed,
    };
    let (element, label, action) = match id {
        "start" => ("service-start", "Start", ServiceAction::Start),
        "stop" => ("service-stop", "Stop", ServiceAction::Stop),
        "restart" => ("service-restart", "Restart", ServiceAction::Restart),
        "open" => {
            return tool_button(
                app,
                button("service-open", "Open Services", true),
                cx.listener(|this, _, _, cx| this.send_command(AppCommand::OpenServices, cx)),
            );
        }
        _ => return div().into_any_element(),
    };
    let enabled = can_run(action, app.selected_service().as_ref());
    tool_button(
        app,
        button(element, label, enabled),
        cx.listener(move |this, _, window, cx| {
            if let Some(service) = this.selected_service() {
                this.request_service_action(&service, action, window, cx);
            }
        }),
    )
}

pub(crate) fn services_view(
    app: &SpikeApp,
    available: f32,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let area = Area::ServicesColumns;
    let toolbar = page_toolbar(app, "Services", SearchField::Services, service_button, cx);
    let services = app.filtered_services();
    let columns = page_columns(&app.layouts.active().content, area);
    let columns_width: f32 = columns.iter().map(|(_, width)| width).sum();
    let table_width = table_width(
        columns_width + app.add_chip_room(Zone::Area(area)),
        available,
    );
    let header = page_header(app, area, &columns, table_width, None, |_, _, _| {}, cx);

    let any = !services.is_empty();
    let body = if services.is_empty() {
        div()
            .flex()
            .justify_center()
            .pt(px(48.0))
            .text_color(rgb(DIM))
            .child(if app.services_query.is_empty() {
                "Waiting for service data."
            } else {
                "No services match your search."
            })
            .into_any_element()
    } else {
        let selected = app.services_selected.clone();
        uniform_list(
            "services-rows",
            services.len(),
            cx.processor(move |_this, range: Range<usize>, _window, cx| {
                services
                    .get(range.clone())
                    .unwrap_or_default()
                    .iter()
                    .zip(range)
                    .map(|(service, index)| {
                        let is_selected = selected.as_deref() == Some(service.name.as_str());
                        service_row(service, index, &columns, table_width, is_selected, cx)
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&app.services_scroll)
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
            "services-scroll",
            table_width,
            &app.services_h_scroll,
            any.then_some(&app.services_scroll),
            header,
            body,
            header_add_chip(app, area, HEADER_HEIGHT, cx),
        ))
        .into_any_element()
}

fn service_row(
    service: &ServiceSnapshot,
    index: usize,
    columns: &[(&'static PartSpec, f32)],
    table_width: f32,
    selected: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let name = service.name.clone();
    let mut row = div()
        .id(("service-row", index))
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
                this.services_selected = Some(name.clone());
                this.set_search_focus(SearchField::Services, false);
                cx.notify();
            }),
        );
    row = with_zone_menu(row, Zone::Area(Area::ServicesColumns), cx);
    if !selected {
        row = row.hover(|style| style.bg(rgb(0x26282b)));
    }
    let status_color = match service.state {
        ServiceState::Running => GREEN,
        ServiceState::Stopped => MUTED,
        ServiceState::Unknown => DIM,
        _ => NETWORK_COLOR,
    };
    for (column, width) in columns {
        let color = match column.id {
            _ if selected => TEXT,
            "name" => TEXT,
            "status" => status_color,
            _ => MUTED,
        };
        row = row.child(detail_cell(
            service_value(column.id, service),
            *width,
            column_style(Area::ServicesColumns, column.id).align_right,
            color,
        ));
    }
    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::catalog;

    fn service(state: ServiceState, accepts_stop: bool) -> ServiceSnapshot {
        ServiceSnapshot {
            name: "Spooler".to_string(),
            display_name: "Print Spooler".to_string(),
            description: "Prints".to_string(),
            group: "SpoolerGroup".to_string(),
            pid: Some(12),
            state,
            accepts_stop,
            accepts_pause: false,
        }
    }

    #[test]
    fn every_services_column_has_a_value() {
        let service = service(ServiceState::Running, true);
        for column in catalog()
            .iter()
            .filter(|part| part.area == Area::ServicesColumns)
        {
            assert_ne!(service_value(column.id, &service), "-", "{}", column.id);
        }
    }

    #[test]
    fn buttons_follow_the_selected_service() {
        let running = service(ServiceState::Running, true);
        let fixed = service(ServiceState::Running, false);
        let stopped = service(ServiceState::Stopped, false);
        let allowed = |service: Option<&ServiceSnapshot>| {
            [
                ServiceAction::Start,
                ServiceAction::Stop,
                ServiceAction::Restart,
            ]
            .map(|action| can_run(action, service))
        };
        assert_eq!(allowed(Some(&running)), [false, true, true]);
        assert_eq!(allowed(Some(&fixed)), [false, false, false]);
        assert_eq!(allowed(Some(&stopped)), [true, false, true]);
        assert_eq!(allowed(None), [false, false, false]);
    }
}
