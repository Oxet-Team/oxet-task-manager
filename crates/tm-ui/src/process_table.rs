//! Processes table drawn from whichever columns the active layout shows.

use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Entity, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, ParentElement, Pixels, Render,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, img, px,
};
use tm_core::{
    Area, DataNeeds, LayoutContent, PartSpec, PowerUsage, ProcessIsolation, ProcessSnapshot,
    ProcessSort, ProcessSortColumn, SavedSort, SortDirection, SystemSnapshot, format_bytes,
    format_disk_rate, format_estimated_watts, format_gpu_percent, format_network_rate,
    format_percent, format_percent_header, format_power_watts_header, one_line, part,
};

use crate::customize::{Flow, Zone, editable, part_spot, with_zone_menu};
use crate::data_table::{part_key, resize_handle};
use crate::process_groups::{arrow, tree_arrow};
use crate::theme::{self, rgb};
use crate::{
    DIM, DetailsColumn, FlatProcess, GREEN, HEADER_BG, HEAT_BASE, HEAT_TOP, MUTED, SpikeApp, TEXT,
    blend_hex,
};

pub(crate) const MAX_WIDTH: f32 = 1400.0;

#[derive(Debug, Clone, Copy)]
pub(crate) struct ColumnStyle {
    pub min: f32,
    pub default: f32,
    /// Right-aligned, heat-colored, with a system total in the header.
    pub metric: bool,
    pub align_right: bool,
}

pub(crate) fn column_style(area: Area, id: &str) -> ColumnStyle {
    let plain = |min, default, align_right| ColumnStyle {
        min,
        default,
        metric: false,
        align_right,
    };
    match area {
        Area::DetailsColumns => {
            let Some(column) = DetailsColumn::from_part_id(id) else {
                return plain(60.0, 160.0, false);
            };
            let width = column.width();
            plain((width * 0.6).clamp(48.0, 120.0), width, column.is_numeric())
        }
        Area::ServicesColumns => match id {
            "pid" => plain(48.0, 72.0, true),
            "description" => plain(120.0, 520.0, false),
            "status" => plain(70.0, 110.0, false),
            "group" => plain(90.0, 210.0, false),
            _ => plain(100.0, 220.0, false),
        },
        Area::StartupColumns => match id {
            "name" => plain(120.0, 240.0, false),
            "publisher" => plain(100.0, 190.0, false),
            "status" => plain(80.0, 120.0, false),
            "source" => plain(120.0, 210.0, false),
            "command" => plain(140.0, 420.0, false),
            _ => plain(100.0, 200.0, false),
        },
        Area::UsersColumns => match id {
            "name" => plain(140.0, 300.0, false),
            "session_id" => plain(44.0, 56.0, true),
            "status" => plain(80.0, 110.0, false),
            "client" => plain(90.0, 140.0, false),
            "cpu" => plain(68.0, 76.0, true),
            "ram" | "disk" | "network" => plain(76.0, 88.0, true),
            "gpu" => plain(60.0, 66.0, true),
            _ => plain(100.0, 180.0, false),
        },
        _ => process_column_style(id),
    }
}

fn process_column_style(id: &str) -> ColumnStyle {
    let (min, default, metric) = match id {
        "name" => (100.0, 420.0, false),
        "status" => (96.0, 124.0, false),
        "publisher" => (120.0, 170.0, false),
        "cpu" => (68.0, 76.0, true),
        "ram" | "disk" | "network" => (76.0, 88.0, true),
        "gpu" => (60.0, 66.0, true),
        "gpu_engine" => (110.0, 140.0, false),
        "power" => (72.0, 86.0, true),
        "power_usage" => (88.0, 108.0, false),
        "power_usage_trend" => (120.0, 144.0, false),
        "isolation" => (100.0, 136.0, false),
        "pid" => (60.0, 72.0, false),
        "command_line" => (120.0, 360.0, false),
        "ram_full" => (84.0, 96.0, true),
        "ram_both" => (140.0, 156.0, true),
        _ => (100.0, 160.0, false),
    };
    ColumnStyle {
        min,
        default,
        metric,
        align_right: metric,
    }
}

/// Visible columns with their widths. Name takes the spare width while it
/// grows automatically.
pub(crate) fn column_widths(content: &LayoutContent, available: f32) -> Vec<(&'static str, f32)> {
    let mut widths: Vec<(&'static str, f32)> = content
        .visible(Area::Columns)
        .iter()
        .map(|column| {
            let style = column_style(Area::Columns, column.id);
            let saved = content.width(Area::Columns, column.id);
            let width = saved
                .filter(|width| width.is_finite())
                .unwrap_or(style.default);
            (column.id, width.clamp(style.min, MAX_WIDTH))
        })
        .collect();
    if content.name_auto_grow {
        let others: f32 = widths
            .iter()
            .filter(|(id, _)| *id != "name")
            .map(|(_, width)| width)
            .sum();
        if let Some((_, width)) = widths.iter_mut().find(|(id, _)| *id == "name") {
            *width = (available - others).max(column_style(Area::Columns, "name").min);
        }
    }
    widths
}

/// The column that carries the icon, indent, and expand arrow.
pub(crate) fn lead_column(content: &LayoutContent) -> &'static str {
    ["name", "process_name", "pid"]
        .into_iter()
        .find(|id| content.shows(Area::Columns, id))
        .unwrap_or("name")
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CellValue {
    Text(String),
    /// Not collected yet.
    Waiting,
    /// Collected, but Windows has no value. Holds the placeholder.
    Missing(&'static str),
}

impl CellValue {
    fn from_option(value: Option<String>, placeholder: &'static str) -> Self {
        value.map_or(Self::Missing(placeholder), Self::Text)
    }

    fn into_text(self) -> (String, bool) {
        match self {
            Self::Text(text) => (text, true),
            Self::Waiting => ("…".to_string(), false),
            Self::Missing(placeholder) => (placeholder.to_string(), false),
        }
    }
}

pub(crate) fn cell_value(id: &str, process: &ProcessSnapshot, collected: DataNeeds) -> CellValue {
    let needs = part(Area::Columns, id).map_or(DataNeeds::NONE, |part| part.needs);
    if !collected.contains(needs) {
        return CellValue::Waiting;
    }
    match id {
        "name" => CellValue::Text(process.display_name().to_string()),
        "status" => CellValue::Text(
            if process.efficiency_mode {
                "Efficiency mode"
            } else {
                ""
            }
            .to_string(),
        ),
        "publisher" => CellValue::from_option(process.publisher.clone(), "—"),
        "pid" => CellValue::Text(process.key.pid.to_string()),
        "process_name" => CellValue::Text(one_line(&process.name).into_owned()),
        "command_line" => CellValue::from_option(
            process
                .details
                .command_line
                .as_deref()
                .map(|line| one_line(line).into_owned()),
            "-",
        ),
        "cpu" => CellValue::Text(format!("{}%", format_percent(process.cpu_percent))),
        "ram" => CellValue::from_option(process.private_working_set_bytes.map(format_bytes), "—"),
        "ram_full" => CellValue::from_option(process.working_set_bytes.map(format_bytes), "-"),
        "ram_both" => {
            let sizes = [process.private_working_set_bytes, process.working_set_bytes];
            let text = |bytes: Option<u64>| bytes.map_or_else(|| "—".to_string(), format_bytes);
            let known = sizes.iter().any(Option::is_some);
            CellValue::from_option(known.then(|| sizes.map(text).join(" / ")), "—")
        }
        "disk" => CellValue::Text(format_disk_rate(process.disk_bytes_per_sec)),
        "network" => CellValue::from_option(
            process
                .network_megabits_per_sec
                .map(|rate| format_network_rate(Some(rate))),
            "—",
        ),
        "gpu" => CellValue::from_option(
            process
                .gpu_percent
                .map(|percent| format_gpu_percent(Some(percent))),
            "—",
        ),
        "gpu_engine" => CellValue::Text(process.gpu_engine.clone().unwrap_or_default()),
        "power" => CellValue::from_option(
            process
                .power_watts
                .map(|watts| format_estimated_watts(Some(watts))),
            "—",
        ),
        "power_usage" => CellValue::Text(process.power_usage().label().to_string()),
        "power_usage_trend" => CellValue::Text(process.power_usage_trend().label().to_string()),
        "isolation" => CellValue::from_option(
            process
                .isolation
                .map(|isolation| isolation.label().to_string()),
            "—",
        ),
        _ => CellValue::Missing("-"),
    }
}

/// How strongly a metric cell is colored, `0.0..=1.0`.
fn heat(id: &str, process: &ProcessSnapshot, total_ram: u64) -> f32 {
    let ram = |bytes: Option<u64>| {
        if total_ram == 0 {
            0.0
        } else {
            ((bytes.unwrap_or(0) as f64 / total_ram as f64) * 4.0).clamp(0.0, 1.0) as f32
        }
    };
    let raw = match id {
        "cpu" => (process.cpu_percent / 100.0).clamp(0.0, 1.0),
        "ram" | "ram_both" => ram(process.private_working_set_bytes),
        "ram_full" => ram(process.working_set_bytes),
        "disk" => ((process.disk_bytes_per_sec / 1_000_000.0) / 50.0)
            .sqrt()
            .clamp(0.0, 1.0) as f32,
        "network" => (process.network_megabits_per_sec.unwrap_or(0.0) / 100.0)
            .sqrt()
            .clamp(0.0, 1.0) as f32,
        "gpu" => (process.gpu_percent.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0),
        "power" => (process.power_watts.unwrap_or(0.0) / 50.0).clamp(0.0, 1.0),
        "power_usage" => power_usage_heat(process.power_usage()),
        "power_usage_trend" => power_usage_heat(process.power_usage_trend()),
        _ => 0.0,
    };
    if raw <= 0.0005 {
        0.0
    } else {
        0.18 + 0.82 * raw.sqrt()
    }
}

fn power_usage_heat(level: PowerUsage) -> f32 {
    match level {
        PowerUsage::VeryLow => 0.0,
        PowerUsage::Low => 0.12,
        PowerUsage::Moderate => 0.35,
        PowerUsage::High => 0.68,
        PowerUsage::VeryHigh => 1.0,
    }
}

pub(crate) fn heat_hex(id: &str, process: &ProcessSnapshot, total_ram: u64) -> u32 {
    let t = heat(id, process, total_ram);
    blend_hex(
        theme::theme_color(HEAT_BASE),
        theme::theme_color(HEAT_TOP),
        t,
    )
}

/// System total shown above a metric column's name.
fn header_total(id: &str, system: Option<&SystemSnapshot>) -> String {
    if id == "power" {
        return format_power_watts_header(system.and_then(|system| system.power_watts));
    }
    format_percent_header(system.and_then(|system| match id {
        "cpu" => Some(system.cpu_percent),
        "ram" | "ram_full" | "ram_both" => Some(system.memory_used_percent()),
        "disk" => system.disk_busy_percent,
        "network" => system.network_percent,
        "gpu" => system.gpu_percent,
        _ => None,
    }))
}

fn header_tooltip(id: &str) -> Option<&'static str> {
    match id {
        "power" => Some(
            "Estimated CPU watts per process (~), apportioned from the measured CPU package energy meter shown at the top.",
        ),
        "power_usage" => Some(
            "Estimated current power draw from CPU, GPU and disk activity (not a hardware sensor).",
        ),
        "power_usage_trend" => Some(
            "Estimated power draw over the last 2 minutes from CPU, GPU and disk activity (not a hardware sensor).",
        ),
        "isolation" => Some(
            "Windows process isolation level from token and protection info. — means Windows denied access.",
        ),
        _ => None,
    }
}

pub(crate) fn process_sort(content: &LayoutContent) -> ProcessSort {
    ProcessSort {
        column: ProcessSortColumn::from_part_id(&content.sort.column)
            .unwrap_or(ProcessSortColumn::CpuPercent),
        direction: if content.sort.descending {
            SortDirection::Descending
        } else {
            SortDirection::Ascending
        },
    }
}

/// Small text box shown on hover.
struct TextTooltip(SharedString);

impl Render for TextTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(600.0))
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(0x3a3a3a))
            .bg(rgb(0x2b2b2b))
            .text_color(rgb(TEXT))
            .text_sm()
            .child(self.0.clone())
    }
}

pub(crate) fn text_tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| TextTooltip(text.clone())).into()
}

#[derive(Clone, Copy)]
pub(crate) struct ResizeDrag {
    area: Area,
    column: &'static str,
    start_x: Pixels,
    start_width: f32,
    moved: bool,
}

impl ResizeDrag {
    /// Width for a pointer position, or `None` until the pointer has moved.
    fn width_at(&self, x: Pixels) -> Option<f32> {
        let delta = (x - self.start_x).as_f32();
        if !self.moved && delta == 0.0 {
            return None;
        }
        let min = column_style(self.area, self.column).min;
        Some((self.start_width + delta).clamp(min, MAX_WIDTH))
    }
}

impl SpikeApp {
    pub(crate) fn apply_resize_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.resizing else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_resize(cx);
            return;
        }
        let Some(width) = drag.width_at(event.position.x) else {
            return;
        };
        if !drag.moved {
            // Only a real drag is an undo step.
            self.record_resize();
            if drag.area == Area::Columns && drag.column == "name" {
                self.layouts.set_name_auto_grow(false);
            }
            if let Some(resizing) = &mut self.resizing {
                resizing.moved = true;
            }
        }
        if self.layouts.active().content.width(drag.area, drag.column) != Some(width) {
            self.layouts.set_width(drag.area, drag.column, width);
            cx.notify();
        }
    }

    pub(crate) fn finish_resize(&mut self, cx: &mut Context<Self>) {
        if self.resizing.take().is_some_and(|drag| drag.moved) {
            self.persist_preferences(cx);
            cx.notify();
        }
    }

    pub(crate) fn start_resize(
        &mut self,
        area: Area,
        column: &'static str,
        width: f32,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.notice_undo = None;
        self.resizing = Some(ResizeDrag {
            area,
            column,
            start_x: event.position.x,
            start_width: width,
            moved: false,
        });
        cx.notify();
    }

    fn toggle_sort(&mut self, column: ProcessSortColumn, cx: &mut Context<Self>) {
        let sort = process_sort(&self.layouts.active().content).toggled(column);
        self.update_layouts(cx, |layouts| {
            layouts.set_sort(SavedSort {
                column: sort.column.part_id().to_string(),
                descending: sort.direction == SortDirection::Descending,
            });
        });
    }
}

pub(crate) fn render_header(
    app: &SpikeApp,
    widths: &[(&'static str, f32)],
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let sort = process_sort(&app.layouts.active().content);
    let mut header = div()
        .id("table-header")
        .flex()
        .flex_row()
        .items_stretch()
        .h(px(48.0))
        .flex_shrink_0()
        .bg(rgb(HEADER_BG))
        .border_b_1()
        .border_color(rgb(0x343434))
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
            this.apply_resize_drag(event, cx);
        }));
    for &(id, width) in widths {
        let Some(column) = part(Area::Columns, id) else {
            continue;
        };
        let Some(sort_column) = ProcessSortColumn::from_part_id(id) else {
            continue;
        };
        let arrow = match sort.direction {
            _ if sort.column != sort_column => "",
            SortDirection::Ascending => " ↑",
            SortDirection::Descending => " ↓",
        };
        let label = format!("{}{arrow}", column.label);
        let mut cell = if app.customizing() {
            editable(app, column, Flow::Row, column.label.into_any_element(), cx)
                .h_full()
                .w(px(width))
                .flex_shrink_0()
                .text_xs()
        } else {
            sortable_header(app, column, sort_column, label, width, cx)
        };
        cell = cell
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top_1()
                    .bottom_1()
                    .w(px(1.0))
                    .bg(rgb(0x343434)),
            )
            .child(resize_handle(Area::Columns, id, width, 48.0, cx));
        header = header.child(cell);
    }
    with_zone_menu(header, Zone::Area(Area::Columns), cx).into_any_element()
}

fn sortable_header(
    app: &SpikeApp,
    column: &'static PartSpec,
    sort_column: ProcessSortColumn,
    label: String,
    width: f32,
    cx: &mut Context<SpikeApp>,
) -> gpui::Stateful<gpui::Div> {
    let id = column.id;
    let mut cell = div()
        .id(("header-cell", part_key(Area::Columns, id)))
        .relative()
        .child(part_spot(app, column))
        .flex()
        .items_center()
        .h_full()
        .w(px(width))
        .flex_shrink_0()
        .px_2()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x2d2d2d)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                this.toggle_sort(sort_column, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.open_part_menu(Area::Columns, id, event, cx);
            }),
        );
    if column_style(Area::Columns, id).metric {
        cell = cell
            .flex_col()
            .items_end()
            .justify_center()
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(header_total(
                        id,
                        app.snapshot.as_ref().map(|snapshot| &snapshot.system),
                    )),
            )
            .child(div().text_xs().text_color(rgb(MUTED)).child(label));
    } else if matches!(id, "power_usage" | "power_usage_trend") {
        cell = cell
            .flex_col()
            .items_start()
            .justify_center()
            .child(div().text_sm().text_color(rgb(DIM)).child("Est."))
            .child(div().text_xs().text_color(rgb(MUTED)).child(label));
    } else {
        cell = cell
            .justify_start()
            .text_xs()
            .text_color(rgb(MUTED))
            .child(label);
    }
    if let Some(tip) = header_tooltip(id)
        && app.menu.is_none()
        && !app.popup_open()
    {
        cell = cell.tooltip(text_tooltip(tip));
    }
    cell
}

pub(crate) struct CellContext {
    pub collected: DataNeeds,
    pub total_ram: u64,
    pub lead: &'static str,
    pub selected: bool,
    /// A menu is open, and a hint would cover it.
    pub menu_open: bool,
    /// Set while the table is a tree, whose arrows are buttons.
    pub tree: Option<Entity<SpikeApp>>,
}

pub(crate) fn render_cell(
    id: &'static str,
    data: &FlatProcess,
    width: f32,
    context: &CellContext,
) -> AnyElement {
    let process = &data.process;
    let (text, known) = cell_value(id, process, context.collected).into_text();
    if column_style(Area::Columns, id).metric {
        let cell = metric_cell(text, width, heat_hex(id, process, context.total_ram));
        let shared_twice = matches!(id, "ram_full" | "ram_both") && data.group_size > 1;
        if shared_twice && data.is_root && !context.menu_open {
            return cell
                .id((id, process.key.pid as usize))
                .tooltip(text_tooltip(
                    "The full RAM is approximate: shared memory can be counted more than once.",
                ))
                .into_any_element();
        }
        return cell.into_any_element();
    }
    if matches!(id, "power_usage" | "power_usage_trend") {
        let color = if !known { DIM } else { TEXT };
        return div()
            .flex()
            .justify_start()
            .items_center()
            .w(px(width))
            .flex_shrink_0()
            .h(px(26.0))
            .px_2()
            .bg(theme::exact(heat_hex(id, process, context.total_ram)))
            .text_color(rgb(color))
            .child(text)
            .into_any_element();
    }

    let color = match id {
        _ if !known => DIM,
        "name" if data.is_root => TEXT,
        _ if context.selected => TEXT,
        "status" => GREEN,
        "isolation" => match process.isolation {
            Some(level) if level.is_sandboxed() => GREEN,
            Some(
                ProcessIsolation::High | ProcessIsolation::System | ProcessIsolation::Protected,
            ) => TEXT,
            _ => MUTED,
        },
        _ => MUTED,
    };
    let tooltip = match id {
        _ if context.menu_open => None,
        "name" => Some(format!(
            "{} (PID {})",
            one_line(&process.name),
            process.key.pid
        )),
        "command_line" if known => process.details.command_line.clone(),
        "isolation" if known => process.isolation.map(|level| level.about().to_string()),
        _ => None,
    };
    let cell = if id == context.lead {
        lead_cell(data, text, width, color, context.tree.clone())
    } else {
        text_cell(&text, width, color)
    };
    match tooltip {
        Some(tooltip) => cell
            .id((
                match id {
                    "name" => "cell-name",
                    "isolation" => "cell-isolation",
                    _ => "cell-command",
                },
                process.key.pid as usize,
            ))
            .tooltip(text_tooltip(tooltip))
            .into_any_element(),
        None => cell.into_any_element(),
    }
}

/// Steps a row is moved to the right at most.
const MAX_INDENT: usize = 8;

/// Expand arrow, icon, and text.
fn lead_cell(
    data: &FlatProcess,
    text: String,
    width: f32,
    color: u32,
    tree: Option<Entity<SpikeApp>>,
) -> gpui::Div {
    // Deep trees keep room for the name.
    let indent = 16.0 * data.depth.min(MAX_INDENT) as f32;
    let arrow: AnyElement = match tree {
        _ if !data.has_children => div().w(px(16.0)).flex_shrink_0().into_any_element(),
        Some(app) => tree_arrow(data.process.key, data.expanded, app).into_any_element(),
        None => arrow(data.expanded).into_any_element(),
    };
    let icon: AnyElement = match data.icon.clone() {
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
    div()
        .flex()
        .flex_row()
        .items_center()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .pl(px(12.0 + indent))
        .pr(px(6.0))
        .child(arrow)
        .child(icon)
        .child(
            div()
                .ml(px(8.0))
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_color(rgb(color))
                .child(text),
        )
}

fn text_cell(text: &str, width: f32, color: u32) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .px_2()
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_color(rgb(color))
                .child(text.to_string()),
        )
}

pub(crate) fn metric_cell(text: String, width: f32, bg: u32) -> gpui::Div {
    let color = if matches!(text.as_str(), "—" | "-" | "…") {
        DIM
    } else {
        TEXT
    };
    div()
        .flex()
        .justify_end()
        .items_center()
        .w(px(width))
        .flex_shrink_0()
        .h(px(26.0))
        .px_1()
        .bg(theme::exact(bg))
        .text_color(rgb(color))
        .child(text)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tm_core::{BuiltIn, ProcessKey, ProcessSort, build_process_groups, catalog};

    pub(crate) fn process(pid: u32, parent_pid: u32) -> ProcessSnapshot {
        ProcessSnapshot {
            key: ProcessKey {
                pid,
                start_time_100ns: u64::from(pid),
            },
            name: "browser.exe".to_string(),
            description: Some("Web Browser".to_string()),
            parent_pid,
            session_id: 1,
            executable_path: None,
            is_windows_image: false,
            has_window: false,
            app_id: None,
            publisher: None,
            efficiency_mode: false,
            cpu_percent: 0.0,
            working_set_bytes: None,
            private_working_set_bytes: None,
            private_bytes: 0,
            disk_bytes_per_sec: 0.0,
            network_megabits_per_sec: None,
            gpu_percent: None,
            gpu_engine: None,
            power_watts: None,
            power_score: 0.0,
            power_trend_score: 0.0,
            isolation: None,
            details: Default::default(),
        }
    }

    fn width(widths: &[(&str, f32)], id: &str) -> f32 {
        widths.iter().find(|(column, _)| *column == id).unwrap().1
    }

    #[test]
    fn name_fills_spare_width_only_when_shown_and_growing() {
        let mut content = LayoutContent::built_in(BuiltIn::Simple);
        // CPU 76 + RAM 88 leaves 836.
        assert_eq!(width(&column_widths(&content, 1000.0), "name"), 836.0);
        // Never narrower than its minimum.
        assert_eq!(width(&column_widths(&content, 200.0), "name"), 100.0);
        content.name_auto_grow = false;
        assert_eq!(width(&column_widths(&content, 1000.0), "name"), 420.0);
        content.name_auto_grow = true;
        content
            .lists
            .insert(Area::Columns, vec!["pid".to_string(), "cpu".to_string()]);
        assert_eq!(
            column_widths(&content, 1000.0),
            [("pid", 72.0), ("cpu", 76.0)]
        );
    }

    #[test]
    fn unusable_saved_widths_are_corrected() {
        let mut content = LayoutContent::built_in(BuiltIn::Simple);
        let set_width = |content: &mut LayoutContent, id: &str, width: f32| {
            content
                .widths
                .entry(Area::Columns)
                .or_default()
                .insert(id.to_string(), width);
        };
        set_width(&mut content, "cpu", 5.0);
        set_width(&mut content, "ram", f32::NAN);
        let widths = column_widths(&content, 1000.0);
        assert_eq!(width(&widths, "cpu"), 68.0);
        assert_eq!(width(&widths, "ram"), 88.0);
        set_width(&mut content, "cpu", 9_000.0);
        assert_eq!(width(&column_widths(&content, 1000.0), "cpu"), 1400.0);
    }

    #[test]
    fn data_that_is_not_collected_is_never_a_number() {
        let mut process = process(1, 0);
        for id in ["ram", "gpu", "network", "command_line"] {
            assert_eq!(
                cell_value(id, &process, DataNeeds::NONE),
                CellValue::Waiting,
                "{id}"
            );
            assert!(
                matches!(
                    cell_value(id, &process, DataNeeds::ALL),
                    CellValue::Missing(_)
                ),
                "{id}"
            );
        }
        process.private_working_set_bytes = Some(0);
        assert!(matches!(
            cell_value("ram", &process, DataNeeds::ALL),
            CellValue::Text(_)
        ));
    }

    #[test]
    fn private_and_full_ram_share_a_column() {
        let mut process = process(1, 0);
        let shown =
            |process: &ProcessSnapshot| cell_value("ram_both", process, DataNeeds::ALL).into_text();
        assert_eq!(shown(&process), ("—".to_string(), false));
        process.working_set_bytes = Some(410 << 20);
        assert_eq!(shown(&process), ("— / 410 MiB".to_string(), true));
        process.private_working_set_bytes = Some(250 << 20);
        assert_eq!(shown(&process), ("250 MiB / 410 MiB".to_string(), true));
        // It is not shown half when the private part is not collected.
        assert_eq!(
            cell_value("ram_both", &process, DataNeeds::NONE),
            CellValue::Waiting
        );
    }

    #[test]
    fn gpu_engine_shows_busiest_engine_and_leaves_idle_blank() {
        let mut process = process(1, 0);
        assert_eq!(
            cell_value("gpu_engine", &process, DataNeeds::NONE),
            CellValue::Waiting
        );
        assert_eq!(
            cell_value("gpu_engine", &process, DataNeeds::ALL).into_text(),
            (String::new(), true)
        );
        process.gpu_engine = Some("GPU 0 - 3D".to_string());
        assert_eq!(
            cell_value("gpu_engine", &process, DataNeeds::ALL).into_text(),
            ("GPU 0 - 3D".to_string(), true)
        );
    }

    #[test]
    fn power_columns_mark_estimates_and_wait_for_data() {
        let mut process = process(1, 0);
        assert_eq!(
            cell_value("power", &process, DataNeeds::NONE),
            CellValue::Waiting
        );
        assert_eq!(
            cell_value("power", &process, DataNeeds::ALL),
            CellValue::Missing("—")
        );
        process.power_watts = Some(3.46);
        assert_eq!(
            cell_value("power", &process, DataNeeds::ALL),
            CellValue::Text("~3.5 W".to_string())
        );

        assert_eq!(
            cell_value("power_usage", &process, DataNeeds::NONE),
            CellValue::Waiting
        );
        process.power_score = 22.0;
        process.power_trend_score = 10.0;
        assert_eq!(
            cell_value("power_usage", &process, DataNeeds::ALL),
            CellValue::Text("High".to_string())
        );
        assert_eq!(
            cell_value("power_usage_trend", &process, DataNeeds::ALL),
            CellValue::Text("Moderate".to_string())
        );
    }

    #[test]
    fn isolation_column_waits_for_data_and_formats_levels() {
        let mut process = process(1, 0);
        assert_eq!(
            cell_value("isolation", &process, DataNeeds::NONE),
            CellValue::Waiting
        );
        assert_eq!(
            cell_value("isolation", &process, DataNeeds::ALL),
            CellValue::Missing("—")
        );
        process.isolation = Some(ProcessIsolation::AppContainer);
        assert_eq!(
            cell_value("isolation", &process, DataNeeds::ALL),
            CellValue::Text("AppContainer".to_string())
        );
        process.isolation = Some(ProcessIsolation::PartiallySandboxed);
        assert_eq!(
            cell_value("isolation", &process, DataNeeds::ALL),
            CellValue::Text("Partially sandboxed".to_string())
        );
    }

    #[test]
    fn every_catalog_column_has_a_value_and_style() {
        for part in catalog().iter().filter(|part| part.area == Area::Columns) {
            let style = column_style(Area::Columns, part.id);
            assert!(style.default >= style.min, "{}", part.id);
            cell_value(part.id, &process(1, 0), DataNeeds::ALL);
        }
    }

    #[test]
    fn names_show_the_software_and_the_process() {
        let mut process = process(7, 0);
        let text = |id: &str, process: &ProcessSnapshot| cell_value(id, process, DataNeeds::ALL);
        assert_eq!(
            text("name", &process),
            CellValue::Text("Web Browser".to_string())
        );
        assert_eq!(
            text("process_name", &process),
            CellValue::Text("browser.exe".to_string())
        );
        process.description = None;
        assert_eq!(
            text("name", &process),
            CellValue::Text("browser.exe".to_string())
        );
    }

    #[test]
    fn group_rows_show_their_main_process() {
        let groups =
            build_process_groups(&[process(41, 40), process(40, 0)], ProcessSort::default());
        assert_eq!(groups.len(), 1);
        assert_eq!(
            cell_value("pid", &groups[0].aggregate, DataNeeds::ALL),
            CellValue::Text("40".to_string())
        );
    }

    #[test]
    fn a_multi_line_command_line_stays_in_its_row() {
        let mut process = process(7, 0);
        process.details.command_line = Some("python -c \"a\nb\"".to_string());
        assert_eq!(
            cell_value("command_line", &process, DataNeeds::ALL),
            CellValue::Text("python -c \"a b\"".to_string())
        );
    }

    #[test]
    fn a_click_on_a_column_edge_is_not_a_resize() {
        let mut drag = ResizeDrag {
            area: Area::Columns,
            column: "cpu",
            start_x: px(200.0),
            start_width: 90.0,
            moved: false,
        };
        assert_eq!(drag.width_at(px(200.0)), None);
        assert_eq!(drag.width_at(px(210.0)), Some(100.0));
        // Once moving, coming back to the start is a real width again.
        drag.moved = true;
        assert_eq!(drag.width_at(px(200.0)), Some(90.0));
        assert_eq!(drag.width_at(px(-900.0)), Some(68.0));
    }
}
