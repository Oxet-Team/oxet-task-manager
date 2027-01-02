//! Details: every process with technical columns, as the layout shows them.

use std::collections::BTreeSet;
use std::ops::Range;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled, div,
    px, uniform_list,
};
use tm_core::{
    Area, DataNeeds, PartSpec, ProcessSnapshot, SavedSort, format_bytes, format_percent, one_line,
};

use crate::customize::{Zone, header_add_chip};
use crate::data_table::{
    HEADER_HEIGHT, page_columns, page_header, page_toolbar, table_card, table_width,
};
use crate::own_commands::command_button;
use crate::process_groups::arrow;
use crate::process_table::{heat_hex, metric_cell};
use crate::search_box::SearchField;
use crate::theme::rgb;
use crate::{
    DIM, DetailsColumn, MUTED, RestrictUniformListScroll, SELECTED_BG, SpikeApp, TABLE_BG, TEXT,
    detail_cell, detail_cell_indented, format_cpu_time, format_ram, format_started_time,
};

/// Left indent for process rows under a Details section heading.
/// Matches the visual content start of indented rows under group headings in Processes (`12 + 16 + 16`).
const DETAILS_ROW_INDENT: f32 = 44.0;

#[derive(Clone)]
pub(crate) enum DetailsRow {
    Section {
        id: &'static str,
        title: String,
        open: bool,
    },
    Process(Box<ProcessSnapshot>),
}

impl DetailsRow {
    pub(crate) fn process(&self) -> Option<&ProcessSnapshot> {
        match self {
            Self::Process(process) => Some(process),
            Self::Section { .. } => None,
        }
    }

    pub(crate) fn heading(&self) -> Option<&'static str> {
        match self {
            Self::Section { id, .. } => Some(id),
            Self::Process(_) => None,
        }
    }
}

/// System/Windows processes without a visible window match Processes' "Windows processes" group.
pub(crate) fn is_system_detail(process: &ProcessSnapshot) -> bool {
    process.is_windows_image && !process.has_window
}

pub(crate) fn details_section_id(process: &ProcessSnapshot) -> &'static str {
    if is_system_detail(process) {
        "system"
    } else {
        "processes"
    }
}

/// Group sorted Details processes into collapsible sections matching Processes' headings.
pub(crate) fn details_rows_grouped(
    processes: &[ProcessSnapshot],
    closed_headings: &BTreeSet<String>,
    searching: bool,
) -> Vec<DetailsRow> {
    let mut normal = Vec::new();
    let mut system = Vec::new();
    for process in processes {
        if is_system_detail(process) {
            system.push(process);
        } else {
            normal.push(process);
        }
    }

    let mut rows = Vec::with_capacity(processes.len() + 2);
    for (id, label, items) in [
        ("processes", "Processes", normal),
        ("system", "System processes", system),
    ] {
        if items.is_empty() {
            continue;
        }
        let open = searching || !closed_headings.contains(id);
        rows.push(DetailsRow::Section {
            id,
            title: format!("{label} ({})", items.len()),
            open,
        });
        if open {
            for process in items {
                rows.push(DetailsRow::Process(Box::new(process.clone())));
            }
        }
    }
    rows
}

/// Text of a cell. Data that was only just switched on shows "…" rather than
/// a zero that looks like a measurement.
pub(crate) fn details_value(
    column: &PartSpec,
    process: &ProcessSnapshot,
    collected: DataNeeds,
) -> String {
    if !collected.contains(column.needs) {
        return "…".to_string();
    }
    let details = &process.details;
    let or_dash = |value: &Option<String>| value.clone().unwrap_or_else(|| "-".to_string());
    let Some(id) = DetailsColumn::from_part_id(column.id) else {
        return "-".to_string();
    };
    match id {
        DetailsColumn::Name => one_line(&process.name).into_owned(),
        DetailsColumn::Pid => process.key.pid.to_string(),
        DetailsColumn::Status => if details.suspended {
            "Suspended"
        } else {
            "Running"
        }
        .to_string(),
        DetailsColumn::User => or_dash(&details.user_name),
        DetailsColumn::Cpu => format!("{}%", format_percent(process.cpu_percent)),
        DetailsColumn::Memory => format_ram(process.private_working_set_bytes),
        DetailsColumn::Commit => format_bytes(details.commit_bytes),
        DetailsColumn::PagedPool => format_bytes(details.paged_pool_bytes),
        DetailsColumn::NonpagedPool => format_bytes(details.nonpaged_pool_bytes),
        DetailsColumn::Priority => details
            .priority
            .map_or_else(|| "-".to_string(), |priority| priority.label().to_string()),
        DetailsColumn::CpuTime => format_cpu_time(details.cpu_time_100ns),
        DetailsColumn::Threads => details.thread_count.to_string(),
        DetailsColumn::Handles => details.handle_count.to_string(),
        DetailsColumn::Platform => or_dash(&details.platform),
        DetailsColumn::Architecture => or_dash(&details.architecture),
        DetailsColumn::StartTime => format_started_time(process.key.start_time_100ns),
        DetailsColumn::Path => or_dash(&process.executable_path),
        DetailsColumn::CommandLine => details
            .command_line
            .as_deref()
            .map_or_else(|| "-".to_string(), |line| one_line(line).into_owned()),
    }
}

impl SpikeApp {
    fn sort_details_by(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let Some(column) = DetailsColumn::from_part_id(id) else {
            return;
        };
        let (current, descending) = self.details_sort();
        let descending = if current == column {
            !descending
        } else {
            column.is_numeric()
        };
        self.update_layouts(cx, |layouts| {
            layouts.set_details_sort(SavedSort {
                column: id.to_string(),
                descending,
            });
        });
    }
}

pub(crate) fn details_view(
    app: &SpikeApp,
    available: f32,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let area = Area::DetailsColumns;
    let (rows, process_count) = app.details_rows();
    let row_count = rows.len();
    let toolbar = page_toolbar(
        app,
        "Details",
        SearchField::Details,
        |app, id, cx| {
            if let Some(button) = command_button(app, id, cx) {
                return button;
            }
            div()
                .text_xs()
                .text_color(rgb(DIM))
                .child(format!("{process_count} processes"))
                .into_any_element()
        },
        cx,
    );
    let columns = page_columns(&app.layouts.active().content, area);
    let columns_width: f32 = columns.iter().map(|(_, width)| width).sum();
    let table_width = table_width(
        columns_width + app.add_chip_room(Zone::Area(area)),
        available,
    );
    let (sorted, descending) = app.details_sort();
    let header = page_header(
        app,
        area,
        &columns,
        table_width,
        Some((sorted.part_id(), descending)),
        SpikeApp::sort_details_by,
        cx,
    );

    let body = if rows.is_empty() {
        div()
            .flex()
            .justify_center()
            .pt(px(48.0))
            .text_color(rgb(DIM))
            .child(if app.details_query.is_empty() {
                "Waiting for process details."
            } else {
                "No processes match your search."
            })
            .into_any_element()
    } else {
        let selected = app.details_selected;
        let selected_heading = app.details_selected_heading;
        let customizing = app.customizing();
        let collected = app.collected();
        let total_ram = app
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.system.physical_total_bytes);
        uniform_list(
            "details-rows",
            row_count,
            cx.processor(move |_this, range: Range<usize>, _window, cx| {
                rows.get(range.clone())
                    .unwrap_or_default()
                    .iter()
                    .zip(range)
                    .map(|(row, index)| match row {
                        DetailsRow::Section { id, title, open } => details_heading(
                            index,
                            id,
                            title.clone(),
                            *open,
                            table_width,
                            selected.is_none() && selected_heading == Some(*id),
                            customizing,
                            cx,
                        ),
                        DetailsRow::Process(process) => {
                            let is_selected = selected == Some(process.key);
                            details_row(
                                process,
                                index,
                                &columns,
                                table_width,
                                is_selected,
                                collected,
                                total_ram,
                                cx,
                            )
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&app.details_scroll)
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
            "details-scroll",
            table_width,
            &app.details_h_scroll,
            (row_count > 0).then_some(&app.details_scroll),
            header,
            body,
            header_add_chip(app, area, HEADER_HEIGHT, cx),
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn details_heading(
    index: usize,
    id: &'static str,
    title: String,
    open: bool,
    table_width: f32,
    selected: bool,
    customizing: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let mut heading = div()
        .id(("details-sec", index))
        .flex()
        .items_center()
        .w(px(table_width))
        .flex_shrink_0()
        .h(px(32.0))
        .px_3()
        .bg(rgb(if selected { SELECTED_BG } else { TABLE_BG }))
        .text_color(rgb(TEXT))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                if this.customizing() {
                    return;
                }
                this.details_selected = None;
                this.details_selected_heading = Some(id);
                this.set_search_focus(SearchField::Details, false);
                if this.details_query.text().trim().is_empty() {
                    this.toggle_details_heading(id, cx);
                } else {
                    cx.notify();
                }
            }),
        )
        .child(arrow(open))
        .child(
            div()
                .ml(px(6.0))
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .child(title),
        );
    if !selected && !customizing {
        heading = heading.hover(|style| style.bg(rgb(0x26282b)));
    }
    heading.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn details_row(
    process: &ProcessSnapshot,
    index: usize,
    columns: &[(&'static PartSpec, f32)],
    table_width: f32,
    selected: bool,
    collected: DataNeeds,
    total_ram: u64,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let key = process.key;
    let menu_process = process.clone();
    let mut row = div()
        .id(("details-row", index))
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
                this.details_selected = Some(key);
                this.details_selected_heading = None;
                this.set_search_focus(SearchField::Details, false);
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                if this.customizing() {
                    this.open_editable_menu(event.position, cx);
                    return;
                }
                let at = event.position;
                this.details_selected_heading = None;
                this.open_details_menu(menu_process.clone(), at.x, at.y, cx);
            }),
        );
    if !selected {
        row = row.hover(|style| style.bg(rgb(0x26282b)));
    }
    for (col_index, (column, width)) in columns.iter().enumerate() {
        let text = details_value(column, process, collected);
        row = row.child(match column.id {
            "cpu" | "ram" => metric_cell(text, *width, heat_hex(column.id, process, total_ram))
                .into_any_element(),
            id => {
                let is_numeric =
                    DetailsColumn::from_part_id(id).is_some_and(DetailsColumn::is_numeric);
                let color = if selected || id == "name" {
                    TEXT
                } else {
                    MUTED
                };
                if col_index == 0 && !is_numeric {
                    detail_cell_indented(text, *width, false, color, DETAILS_ROW_INDENT)
                } else {
                    detail_cell(text, *width, is_numeric, color)
                }
            }
        });
    }
    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::catalog;

    fn shape(rows: &[DetailsRow]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                DetailsRow::Section { title, open, .. } => {
                    format!("{}{title}", if *open { "-" } else { "+" })
                }
                DetailsRow::Process(process) => format!("pid:{}", process.key.pid),
            })
            .collect()
    }

    #[test]
    fn data_that_was_not_collected_is_never_a_number() {
        let process = crate::process_table::tests::process(7, 0);
        for column in catalog()
            .iter()
            .filter(|part| part.area == Area::DetailsColumns)
        {
            assert_ne!(details_value(column, &process, DataNeeds::ALL), "…");
            assert_eq!(
                details_value(column, &process, DataNeeds::NONE) == "…",
                column.needs != DataNeeds::NONE,
                "{}",
                column.id
            );
        }
    }

    #[test]
    fn groups_normal_and_system_processes_with_collapsible_sections() {
        let mut app = crate::process_table::tests::process(10, 0);
        app.is_windows_image = false;
        let mut explorer = crate::process_table::tests::process(20, 0);
        explorer.is_windows_image = true;
        explorer.has_window = true;
        let mut idle = crate::process_table::tests::process(0, 0);
        idle.name = "System Idle Process".to_string();
        idle.is_windows_image = true;
        idle.has_window = false;
        let mut svchost = crate::process_table::tests::process(40, 0);
        svchost.is_windows_image = true;
        svchost.has_window = false;

        let list = [app, explorer, idle, svchost];
        let mut closed = BTreeSet::new();
        assert_eq!(
            shape(&details_rows_grouped(&list, &closed, false)),
            [
                "-Processes (2)",
                "pid:10",
                "pid:20",
                "-System processes (2)",
                "pid:0",
                "pid:40",
            ]
        );

        closed.insert("system".to_string());
        assert_eq!(
            shape(&details_rows_grouped(&list, &closed, false)),
            [
                "-Processes (2)",
                "pid:10",
                "pid:20",
                "+System processes (2)"
            ]
        );

        // Searching expands collapsed sections automatically.
        assert_eq!(
            shape(&details_rows_grouped(&list, &closed, true)),
            [
                "-Processes (2)",
                "pid:10",
                "pid:20",
                "-System processes (2)",
                "pid:0",
                "pid:40",
            ]
        );
    }

    #[test]
    fn omits_empty_sections() {
        let mut idle = crate::process_table::tests::process(0, 0);
        idle.is_windows_image = true;
        idle.has_window = false;
        assert_eq!(
            shape(&details_rows_grouped(&[idle], &BTreeSet::new(), false)),
            ["-System processes (1)", "pid:0"]
        );
    }
}
