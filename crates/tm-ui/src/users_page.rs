//! Signed-in Windows users with their processes and summed resource use.

use std::ops::Range;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement,
    RenderImage, StatefulInteractiveElement, Styled, StyledImage, div, img, px, uniform_list,
};
use tm_core::{
    Area, DataNeeds, PartSpec, ProcessKey, ProcessSnapshot, ProcessTarget, SessionState,
    UserSessionAction, UserSessionSnapshot, format_bytes, format_disk_rate, format_gpu_percent,
    format_network_rate, format_percent, one_line,
};

use crate::customize::{Zone, header_add_chip, with_zone_menu};
use crate::data_table::{
    HEADER_HEIGHT, page_columns, page_header, page_toolbar, table_card, table_width,
};
use crate::process_groups::arrow;
use crate::process_table::{column_style, metric_cell, text_tooltip};
use crate::search_box::SearchField;
use crate::theme::{self, rgb};
use crate::toolbar::{ButtonLook, ToolButton, part_icon, tool_button};
use crate::{
    DIM, GREEN, HEAT_BASE, HEAT_TOP, MUTED, RestrictUniformListScroll, SELECTED_BG, SpikeApp,
    TABLE_BG, TEXT, blend_hex, detail_cell,
};

/// Which row is selected on the Users tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UserSelection {
    Session(u32),
    Process(ProcessKey),
}

/// One row in the flattened Users table: either a signed-in user session with
/// summed totals, or an app group / child process running in that session.
#[derive(Debug, Clone)]
pub(crate) enum UserRow {
    Session {
        session: UserSessionSnapshot,
        process_count: usize,
        cpu_percent: f32,
        ram_bytes: Option<u64>,
        disk_bytes_per_sec: f64,
        network_mbps: Option<f64>,
        gpu_percent: Option<f32>,
        expanded: bool,
    },
    Process {
        process: Box<ProcessSnapshot>,
        targets: Vec<ProcessTarget>,
        icon: Option<Arc<RenderImage>>,
        is_root: bool,
        has_children: bool,
        expanded: bool,
        depth: usize,
    },
}

impl UserRow {
    pub(crate) fn selection(&self) -> UserSelection {
        match self {
            Self::Session { session, .. } => UserSelection::Session(session.session_id),
            Self::Process { process, .. } => UserSelection::Process(process.key),
        }
    }
}

pub(crate) fn can_control_session(
    session: Option<&UserSessionSnapshot>,
    action: UserSessionAction,
) -> bool {
    let Some(session) = session else {
        return false;
    };
    match action {
        UserSessionAction::Disconnect => session.state.is_active(),
        UserSessionAction::SignOut => true,
    }
}

fn users_button(app: &SpikeApp, id: &'static str, cx: &mut Context<SpikeApp>) -> AnyElement {
    let button = |element, label, enabled| ToolButton {
        id: element,
        icon: part_icon(Area::UsersToolbar, id).unwrap_or_default(),
        label,
        enabled,
        look: ButtonLook::Framed,
    };
    let session = app.selected_user_session();
    let process = app.selected_user_process();
    match id {
        "disconnect" => tool_button(
            app,
            button(
                "users-disconnect",
                "Disconnect",
                can_control_session(session.as_ref(), UserSessionAction::Disconnect),
            ),
            cx.listener(|this, _, window, cx| {
                if let Some(session) = this.selected_user_session() {
                    this.request_user_session_action(
                        &session,
                        UserSessionAction::Disconnect,
                        window,
                        cx,
                    );
                }
            }),
        ),
        "sign_out" => tool_button(
            app,
            button(
                "users-sign-out",
                "Sign out",
                can_control_session(session.as_ref(), UserSessionAction::SignOut),
            ),
            cx.listener(|this, _, window, cx| {
                if let Some(session) = this.selected_user_session() {
                    this.request_user_session_action(
                        &session,
                        UserSessionAction::SignOut,
                        window,
                        cx,
                    );
                }
            }),
        ),
        "end" => tool_button(
            app,
            button("users-end-task", "End task", process.is_some()),
            cx.listener(|this, _, window, cx| {
                if let Some((process, targets)) = this.selected_user_process() {
                    this.open_end_dialog(&process, targets, false, window, cx);
                }
            }),
        ),
        _ => div().into_any_element(),
    }
}

pub(crate) fn users_view(app: &SpikeApp, available: f32, cx: &mut Context<SpikeApp>) -> AnyElement {
    let area = Area::UsersColumns;
    let toolbar = page_toolbar(app, "Users", SearchField::Users, users_button, cx);
    let rows = app.filtered_user_rows();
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
        Some(app.users_sort),
        |this, column, cx| this.toggle_users_sort(column, cx),
        cx,
    );

    let any = !rows.is_empty();
    let body = if rows.is_empty() {
        div()
            .flex()
            .justify_center()
            .pt(px(48.0))
            .text_color(rgb(DIM))
            .child(if app.users_query.is_empty() {
                "Waiting for user session data."
            } else {
                "No users or processes match your search."
            })
            .into_any_element()
    } else {
        let selected = app.users_selected;
        let collected = app
            .snapshot
            .as_ref()
            .map_or(DataNeeds::NONE, |snapshot| snapshot.collected);
        let total_ram = app
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.system.physical_total_bytes);
        let menu_open = app.menu.is_some() || app.popup_open();
        uniform_list(
            "users-rows",
            rows.len(),
            cx.processor(move |_this, range: Range<usize>, _window, cx| {
                rows.get(range.clone())
                    .unwrap_or_default()
                    .iter()
                    .zip(range)
                    .map(|(row, index)| {
                        let is_selected = selected == Some(row.selection());
                        render_user_row(
                            row,
                            index,
                            &columns,
                            table_width,
                            is_selected,
                            collected,
                            total_ram,
                            menu_open,
                            cx,
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&app.users_scroll)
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
            "users-scroll",
            table_width,
            &app.users_h_scroll,
            any.then_some(&app.users_scroll),
            header,
            body,
            header_add_chip(app, area, HEADER_HEIGHT, cx),
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_user_row(
    item: &UserRow,
    index: usize,
    columns: &[(&'static PartSpec, f32)],
    table_width: f32,
    selected: bool,
    collected: DataNeeds,
    total_ram: u64,
    menu_open: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let selection = item.selection();
    let toggle_action = match item {
        UserRow::Session { session, .. } => Some(UserToggle::Session(session.session_id)),
        UserRow::Process {
            process,
            has_children: true,
            ..
        } => Some(UserToggle::Group(process.key)),
        UserRow::Process { .. } => None,
    };
    let mut row = div()
        .id(("user-row", index))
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
                this.users_selected = Some(selection);
                this.set_search_focus(SearchField::Users, false);
                // Match Processes: clicking anywhere on a user heading or
                // multi-process app row selects and toggles it.
                if this.users_query.text().trim().is_empty() {
                    match toggle_action {
                        Some(UserToggle::Session(sid)) => {
                            this.toggle_user_session_expanded(sid, cx);
                            return;
                        }
                        Some(UserToggle::Group(key)) => {
                            this.toggle_user_group_expanded(key, cx);
                            return;
                        }
                        None => {}
                    }
                }
                cx.notify();
            }),
        );
    row = with_zone_menu(row, Zone::Area(Area::UsersColumns), cx);
    if !selected {
        row = row.hover(|style| style.bg(rgb(0x26282b)));
    }

    match item {
        UserRow::Session {
            session,
            process_count,
            cpu_percent,
            ram_bytes,
            disk_bytes_per_sec,
            network_mbps,
            gpu_percent,
            expanded,
        } => {
            let sid = session.session_id;
            let status_color = match session.state {
                SessionState::Active | SessionState::Connected => GREEN,
                SessionState::Disconnected | SessionState::Idle => MUTED,
                SessionState::Other => DIM,
            };
            for (column, width) in columns {
                let id = column.id;
                if id == "name" {
                    let label = format!("{} ({process_count})", session.user_name);
                    let mut tip = format!("{} (Session {})", session.qualified_name(), sid);
                    if session.is_current {
                        tip.push_str(" · current session");
                    }
                    let mut cell = div()
                        .id(("user-name-cell", sid as usize))
                        .flex()
                        .flex_row()
                        .items_center()
                        .w(px(*width))
                        .flex_shrink_0()
                        .h_full()
                        .pl(px(12.0))
                        .pr(px(6.0))
                        .child(arrow(*expanded))
                        .child(
                            div()
                                .ml(px(6.0))
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT))
                                .child(label),
                        );
                    if !menu_open {
                        cell = cell.tooltip(text_tooltip(tip));
                    }
                    row = row.child(cell);
                } else if is_metric_col(id) {
                    let (text, heat) = metric_display(
                        id,
                        *cpu_percent,
                        *ram_bytes,
                        *disk_bytes_per_sec,
                        *network_mbps,
                        *gpu_percent,
                        collected,
                        total_ram,
                    );
                    row = row.child(metric_cell(text, *width, heat_color(heat)));
                } else {
                    let text = match id {
                        "session_id" => sid.to_string(),
                        "status" => session.state.label().to_string(),
                        "client" => session.client_name.clone(),
                        _ => "—".to_string(),
                    };
                    let color = match id {
                        _ if selected => TEXT,
                        "status" => status_color,
                        _ => MUTED,
                    };
                    row = row.child(detail_cell(
                        text,
                        *width,
                        column_style(Area::UsersColumns, id).align_right,
                        color,
                    ));
                }
            }
        }
        UserRow::Process {
            process,
            icon,
            is_root,
            has_children,
            expanded,
            depth,
            ..
        } => {
            for (column, width) in columns {
                let id = column.id;
                if id == "name" {
                    let indent = 24.0 + 16.0 * (*depth as f32);
                    let arrow_el: AnyElement = if *has_children {
                        arrow(*expanded).into_any_element()
                    } else {
                        div().w(px(16.0)).flex_shrink_0().into_any_element()
                    };
                    let icon_el: AnyElement = match icon.clone() {
                        Some(icon) => img(icon)
                            .w(px(16.0))
                            .h(px(16.0))
                            .flex_shrink_0()
                            .object_fit(ObjectFit::Contain)
                            .into_any_element(),
                        None => div()
                            .w(px(16.0))
                            .h(px(16.0))
                            .flex_shrink_0()
                            .rounded_sm()
                            .bg(rgb(0x343a40))
                            .into_any_element(),
                    };
                    let text_color = if *is_root || selected { TEXT } else { MUTED };
                    let mut cell = div()
                        .id(("user-proc-cell", process.key.pid as usize))
                        .flex()
                        .flex_row()
                        .items_center()
                        .w(px(*width))
                        .flex_shrink_0()
                        .h_full()
                        .pl(px(indent))
                        .pr(px(6.0))
                        .child(arrow_el)
                        .child(icon_el)
                        .child(
                            div()
                                .ml(px(8.0))
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .text_color(rgb(text_color))
                                .child(process.display_name().to_string()),
                        );
                    if !menu_open {
                        cell = cell.tooltip(text_tooltip(format!(
                            "{} (PID {})",
                            one_line(&process.name),
                            process.key.pid
                        )));
                    }
                    row = row.child(cell);
                } else if is_metric_col(id) {
                    let (text, heat) = metric_display(
                        id,
                        process.cpu_percent,
                        process.private_working_set_bytes,
                        process.disk_bytes_per_sec,
                        process.network_megabits_per_sec,
                        process.gpu_percent,
                        collected,
                        total_ram,
                    );
                    row = row.child(metric_cell(text, *width, heat_color(heat)));
                } else {
                    let text = match id {
                        "session_id" => String::new(),
                        "status" => {
                            if process.efficiency_mode {
                                "Efficiency mode".to_string()
                            } else {
                                String::new()
                            }
                        }
                        "client" => String::new(),
                        _ => String::new(),
                    };
                    let color = if id == "status" && !selected {
                        GREEN
                    } else if selected {
                        TEXT
                    } else {
                        MUTED
                    };
                    row = row.child(detail_cell(
                        text,
                        *width,
                        column_style(Area::UsersColumns, id).align_right,
                        color,
                    ));
                }
            }
        }
    }
    row.into_any_element()
}

#[derive(Clone, Copy)]
enum UserToggle {
    Session(u32),
    Group(ProcessKey),
}

fn is_metric_col(id: &str) -> bool {
    matches!(id, "cpu" | "ram" | "disk" | "network" | "gpu")
}

#[allow(clippy::too_many_arguments)]
fn metric_display(
    id: &str,
    cpu: f32,
    ram: Option<u64>,
    disk: f64,
    network: Option<f64>,
    gpu: Option<f32>,
    collected: DataNeeds,
    total_ram: u64,
) -> (String, f32) {
    let needed = match id {
        "ram" => DataNeeds::PRIVATE_RAM,
        "network" => DataNeeds::PROCESS_NETWORK,
        "gpu" => DataNeeds::GPU,
        _ => DataNeeds::NONE,
    };
    if !collected.contains(needed) {
        return ("…".to_string(), 0.0);
    }
    let text = match id {
        "cpu" => format!("{}%", format_percent(cpu)),
        "ram" => ram.map_or_else(|| "—".to_string(), format_bytes),
        "disk" => format_disk_rate(disk),
        "network" => network.map_or_else(|| "—".to_string(), |v| format_network_rate(Some(v))),
        "gpu" => gpu.map_or_else(|| "—".to_string(), |v| format_gpu_percent(Some(v))),
        _ => "—".to_string(),
    };
    let raw = match id {
        "cpu" => (cpu / 100.0).clamp(0.0, 1.0),
        "ram" => {
            if total_ram == 0 {
                0.0
            } else {
                ((ram.unwrap_or(0) as f64 / total_ram as f64) * 4.0).clamp(0.0, 1.0) as f32
            }
        }
        "disk" => ((disk / 1_000_000.0) / 50.0).sqrt().clamp(0.0, 1.0) as f32,
        "network" => (network.unwrap_or(0.0) / 100.0).sqrt().clamp(0.0, 1.0) as f32,
        "gpu" => (gpu.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0),
        _ => 0.0,
    };
    let heat = if raw <= 0.0005 {
        0.0
    } else {
        0.18 + 0.82 * raw.sqrt()
    };
    (text, heat)
}

fn heat_color(t: f32) -> u32 {
    blend_hex(
        theme::theme_color(HEAT_BASE),
        theme::theme_color(HEAT_TOP),
        t,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::catalog;

    #[test]
    fn disconnect_requires_active_session_and_sign_out_allows_any() {
        let active = UserSessionSnapshot {
            session_id: 1,
            user_name: "mike".to_string(),
            domain: "PC".to_string(),
            client_name: "Console".to_string(),
            state: SessionState::Active,
            is_current: true,
        };
        let disconnected = UserSessionSnapshot {
            state: SessionState::Disconnected,
            ..active.clone()
        };
        assert!(can_control_session(
            Some(&active),
            UserSessionAction::Disconnect
        ));
        assert!(can_control_session(
            Some(&active),
            UserSessionAction::SignOut
        ));
        assert!(!can_control_session(
            Some(&disconnected),
            UserSessionAction::Disconnect
        ));
        assert!(can_control_session(
            Some(&disconnected),
            UserSessionAction::SignOut
        ));
        assert!(!can_control_session(None, UserSessionAction::SignOut));
    }

    #[test]
    fn every_users_column_has_a_valid_style() {
        for part in catalog().iter().filter(|p| p.area == Area::UsersColumns) {
            let style = column_style(Area::UsersColumns, part.id);
            assert!(style.default >= style.min, "{}", part.id);
        }
    }
}
