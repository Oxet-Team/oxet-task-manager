//! Processes preview side pane: live RAM, CPU, disk, network, and GPU graphs
//! plus Priority and quick actions for the selected process or app group.

use gpui::{
    AnyElement, Axis, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ObjectFit, ParentElement, Pixels, SharedString, StatefulInteractiveElement,
    Styled, StyledImage, div, img, px,
};
use tm_core::{
    DataNeeds, Page, Priority, ProcessHistory, ProcessKey, ProcessSample, format_bytes,
    format_disk_rate, format_gpu_percent, format_network_rate, format_percent, one_line,
};

use crate::graph_hover::{
    GraphHoverConfig, PREVIEW_SYNC_GROUP, format_clock_time, graph_id_hash, hover_index,
    interactive_scaled_line_graph, local_seconds_of_day,
};
use crate::network_switch::NetworkSwitch;
use crate::process_parts::shown_tab;
use crate::scroll_bar::scroll_area;
use crate::theme::{ACCENT_LINE, rgb};
use crate::{
    CPU_COLOR, DIM, DISK_COLOR, FlatProcess, GPU_COLOR, GraphUnit, MEMORY_COLOR, MUTED,
    NETWORK_COLOR, SpikeApp, TABLE_BG, TEXT, flat_action_button, flat_button, nice_ceiling,
};

pub(crate) const PREVIEW_MIN_WIDTH: f32 = 240.0;
pub(crate) const PREVIEW_MAX_WIDTH: f32 = 560.0;
pub(crate) const DEFAULT_PREVIEW_WIDTH: f32 = 330.0;
pub(crate) const PREVIEW_SPLITTER_WIDTH: f32 = 6.0;

pub(crate) fn clamp_preview_width(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(PREVIEW_MIN_WIDTH, PREVIEW_MAX_WIDTH)
    } else {
        DEFAULT_PREVIEW_WIDTH
    }
}

/// Active drag state for resizing the preview pane splitter.
#[derive(Clone, Copy)]
pub(crate) struct PreviewResizeDrag {
    start_x: Pixels,
    start_width: f32,
    moved: bool,
}

impl PreviewResizeDrag {
    pub(crate) fn width_at(self, x: Pixels) -> Option<f32> {
        let delta = (self.start_x - x).as_f32();
        if !self.moved && delta.abs() < 2.0 {
            return None;
        }
        Some(clamp_preview_width(self.start_width + delta))
    }
}

/// Extracted graph series for a selected process or process group.
struct PreviewSeries {
    cpu: Vec<f64>,
    ram: Vec<f64>,
    disk: Vec<f64>,
    network_bytes: Vec<f64>,
    gpu: Vec<f64>,
    timestamps: Vec<u32>,
    has_network: bool,
    has_gpu: bool,
}

impl PreviewSeries {
    fn from_samples(
        samples: &[ProcessSample],
        history: &ProcessHistory,
        fallback: &FlatProcess,
        collected: DataNeeds,
    ) -> Self {
        let mut cpu = Vec::with_capacity(samples.len().max(2));
        let mut ram = Vec::with_capacity(samples.len().max(2));
        let mut disk = Vec::with_capacity(samples.len().max(2));
        let mut network_bytes = Vec::with_capacity(samples.len().max(2));
        let mut gpu = Vec::with_capacity(samples.len().max(2));
        let mut timestamps = Vec::with_capacity(samples.len().max(2));
        let mut has_network = false;
        let mut has_gpu = false;
        let now = local_seconds_of_day();

        for sample in samples {
            cpu.push(f64::from(sample.cpu_percent));
            ram.push(sample.ram_bytes().unwrap_or(0) as f64);
            disk.push(f64::from(sample.disk_bytes_per_sec));
            if let Some(mbps) = sample.network_mbps() {
                has_network = true;
                network_bytes.push(f64::from(mbps) * 125_000.0);
            } else {
                network_bytes.push(0.0);
            }
            if let Some(pct) = sample.gpu_percent() {
                has_gpu = true;
                gpu.push(f64::from(pct));
            } else {
                gpu.push(0.0);
            }
            timestamps.push(history.timestamp_for(sample.seq).unwrap_or(now));
        }

        if samples.is_empty() {
            let p = &fallback.process;
            cpu.push(f64::from(p.cpu_percent));
            ram.push(p.private_working_set_bytes.unwrap_or(0) as f64);
            disk.push(p.disk_bytes_per_sec);
            if collected.contains(DataNeeds::PROCESS_NETWORK)
                && let Some(mbps) = p.network_megabits_per_sec
            {
                has_network = true;
                network_bytes.push(mbps * 125_000.0);
            } else {
                network_bytes.push(0.0);
            }
            if collected.contains(DataNeeds::GPU)
                && let Some(pct) = p.gpu_percent
            {
                has_gpu = true;
                gpu.push(f64::from(pct));
            } else {
                gpu.push(0.0);
            }
            timestamps.push(now);
        }

        // A single point needs a duplicate so the sparkline renders a clean baseline right away.
        for series in [&mut cpu, &mut ram, &mut disk, &mut network_bytes, &mut gpu] {
            if series.len() == 1 {
                series.push(series[0]);
            }
        }
        if timestamps.len() == 1 {
            timestamps.push(timestamps[0]);
        }

        Self {
            cpu,
            ram,
            disk,
            network_bytes,
            gpu,
            timestamps,
            has_network,
            has_gpu,
        }
    }
}

impl SpikeApp {
    pub(crate) fn toggle_preview_pane(&mut self, cx: &mut Context<Self>) {
        self.preview_open = !self.preview_open;
        if self.preview_open {
            if let Some(snapshot) = &self.snapshot {
                self.process_history.record_at(
                    &snapshot.processes,
                    snapshot.collected,
                    self.history_minutes,
                    self.refresh_ms,
                    local_seconds_of_day(),
                );
            }
        } else {
            self.process_history.clear();
            self.preview_resizing = None;
            if self
                .graph_hover
                .is_some_and(|h| h.sync_group == Some(PREVIEW_SYNC_GROUP))
            {
                self.graph_hover = None;
            }
        }
        self.request_data();
        self.persist_preferences(cx);
        cx.notify();
    }

    pub(crate) fn start_preview_resize(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.preview_resizing = Some(PreviewResizeDrag {
            start_x: event.position.x,
            start_width: self.preview_width,
            moved: false,
        });
        cx.notify();
    }

    pub(crate) fn apply_preview_resize(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.preview_resizing else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_preview_resize(cx);
            return;
        }
        let Some(width) = drag.width_at(event.position.x) else {
            return;
        };
        if let Some(resizing) = &mut self.preview_resizing {
            resizing.moved = true;
        }
        if (self.preview_width - width).abs() > 0.5 {
            self.preview_width = width;
            cx.notify();
        }
    }

    pub(crate) fn finish_preview_resize(&mut self, cx: &mut Context<Self>) {
        if self.preview_resizing.take().is_some_and(|drag| drag.moved) {
            self.persist_preferences(cx);
            cx.notify();
        }
    }
}

/// Draggable vertical splitter between the Processes table and the preview pane.
pub(crate) fn preview_splitter(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> AnyElement {
    let dragging = app.preview_resizing.is_some();
    div()
        .id("preview-splitter")
        .w(px(PREVIEW_SPLITTER_WIDTH))
        .h_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .cursor_col_resize()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.start_preview_resize(event, cx);
                cx.stop_propagation();
            }),
        )
        .child(
            div()
                .w(px(2.0))
                .h(px(48.0))
                .rounded_full()
                .bg(rgb(if dragging { ACCENT_LINE } else { 0x3a3a3a })),
        )
        .hover(|style| style.bg(rgb(0x26282b)))
        .into_any_element()
}

/// Side pane showing live per-process graphs, priority controls, and quick actions.
pub(crate) fn preview_pane(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> AnyElement {
    let selected = app.selected_row();
    let header = preview_header(selected.as_ref(), cx);
    let body: AnyElement = match selected {
        Some(data) => preview_body(app, &data, cx),
        None => div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .flex_1()
            .px_4()
            .text_center()
            .text_xs()
            .text_color(rgb(DIM))
            .child("Select a process to view its live RAM, CPU, disk, network, and GPU graphs.")
            .into_any_element(),
    };

    div()
        .id("process-preview-pane")
        .flex()
        .flex_col()
        .w(px(app.preview_width))
        .flex_shrink_0()
        .h_full()
        .min_h(px(0.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(0x333333))
        .bg(rgb(TABLE_BG))
        .overflow_hidden()
        .child(header)
        .child(body)
        .into_any_element()
}

fn preview_header(selected: Option<&FlatProcess>, cx: &mut Context<SpikeApp>) -> AnyElement {
    let (title, subtitle, icon) = match selected {
        Some(data) => {
            let title = data.process.display_name().to_string();
            let exe = one_line(&data.process.name);
            let subtitle = if data.group_size > 1 && data.is_root {
                format!(
                    "{} processes · PID {}",
                    data.group_size, data.process.key.pid
                )
            } else {
                format!("{exe} · PID {}", data.process.key.pid)
            };
            (title, subtitle, data.icon.clone())
        }
        None => (
            "Preview".to_string(),
            "No process selected".to_string(),
            None,
        ),
    };

    let icon_el: AnyElement = match icon {
        Some(icon) => img(icon)
            .w(px(20.0))
            .h(px(20.0))
            .flex_shrink_0()
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        None => div()
            .w(px(20.0))
            .h(px(20.0))
            .flex_shrink_0()
            .rounded_sm()
            .bg(rgb(0x343a40))
            .into_any_element(),
    };

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(0x2a2a2a))
        .bg(rgb(0x242424))
        .child(icon_el)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(DIM))
                        .truncate()
                        .child(subtitle),
                ),
        )
        .child(
            div()
                .id("preview-close")
                .flex()
                .items_center()
                .justify_center()
                .w(px(24.0))
                .h(px(24.0))
                .rounded_sm()
                .text_color(rgb(MUTED))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0x262b31)).text_color(rgb(TEXT)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.toggle_preview_pane(cx)),
                )
                .child("×"),
        )
        .into_any_element()
}

fn preview_body(app: &SpikeApp, data: &FlatProcess, cx: &mut Context<SpikeApp>) -> AnyElement {
    let collected = app.collected();
    let keys: Vec<ProcessKey> = data.targets.iter().map(|target| target.key).collect();
    let samples = app.process_history.combined_series(&keys);
    let series = PreviewSeries::from_samples(&samples, &app.process_history, data, collected);
    let process = &data.process;

    let synced_idx = app
        .graph_hover
        .filter(|h| h.sync_group == Some(PREVIEW_SYNC_GROUP))
        .and_then(|h| hover_index(h.fraction, series.cpu.len()));

    let window_note = if let Some(idx) = synced_idx {
        let clock = series
            .timestamps
            .get(idx)
            .copied()
            .map(format_clock_time)
            .unwrap_or_else(|| "—".to_string());
        format!("At {clock} · Past {} min", app.history_minutes)
    } else {
        format!(
            "Past {} min · {}s refresh",
            app.history_minutes,
            app.refresh_ms / 1000
        )
    };

    let hover_cfg = |id: &'static str| GraphHoverConfig {
        graph_id: graph_id_hash(id),
        element_id: SharedString::from(id),
        sync_group: Some(PREVIEW_SYNC_GROUP),
        timestamps: &series.timestamps,
        active_hover: app.graph_hover,
    };

    let cpu_peak = peak(&series.cpu);
    let cpu_scale = nice_ceiling(cpu_peak.max(10.0)).min(100.0);
    let cpu_now = match synced_idx {
        Some(idx) => format!("{}%", format_percent(series.cpu[idx] as f32)),
        None => format!("{}%", format_percent(process.cpu_percent)),
    };
    let cpu_card = graph_card(
        "CPU",
        cpu_now,
        format!("Peak {}%", format_percent(cpu_peak as f32)),
        interactive_scaled_line_graph(
            &series.cpu,
            CPU_COLOR,
            48.0,
            true,
            false,
            GraphUnit::Percent,
            cpu_scale,
            hover_cfg("preview-graph-cpu"),
            cx,
        ),
    );

    let ram_now = match synced_idx {
        Some(idx) => format_bytes(series.ram[idx].max(0.0) as u64),
        None => process
            .private_working_set_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "—".to_string()),
    };
    let ram_peak = peak(&series.ram);
    let ram_scale = nice_ceiling(ram_peak.max(16.0 * 1024.0 * 1024.0));
    let ram_card = graph_card(
        "RAM",
        ram_now,
        format!("Peak {}", format_bytes(ram_peak as u64)),
        interactive_scaled_line_graph(
            &series.ram,
            MEMORY_COLOR,
            48.0,
            true,
            false,
            GraphUnit::Bytes,
            ram_scale,
            hover_cfg("preview-graph-ram"),
            cx,
        ),
    );

    let disk_peak = peak(&series.disk);
    let disk_scale = nice_ceiling(disk_peak.max(1024.0 * 1024.0));
    let disk_now = match synced_idx {
        Some(idx) => format_disk_rate(series.disk[idx]),
        None => format_disk_rate(process.disk_bytes_per_sec),
    };
    let disk_card = graph_card(
        "Disk",
        disk_now,
        format!("Peak {}", format_disk_rate(disk_peak)),
        interactive_scaled_line_graph(
            &series.disk,
            DISK_COLOR,
            48.0,
            true,
            false,
            GraphUnit::BytesPerSecond,
            disk_scale,
            hover_cfg("preview-graph-disk"),
            cx,
        ),
    );

    let net_off = matches!(
        app.network_switch(),
        NetworkSwitch::Off { .. } | NetworkSwitch::Failed(_)
    );
    let net_now = if net_off {
        "Off".to_string()
    } else if let Some(idx) = synced_idx {
        if series.has_network {
            format_network_rate(Some(series.network_bytes[idx] / 125_000.0))
        } else {
            "—".to_string()
        }
    } else if collected.contains(DataNeeds::PROCESS_NETWORK) {
        format_network_rate(process.network_megabits_per_sec)
    } else {
        "…".to_string()
    };
    let net_sub = if net_off {
        "Activate Network in toolbar".to_string()
    } else if series.has_network {
        format!(
            "Peak {}",
            format_network_rate(Some(peak(&series.network_bytes) / 125_000.0))
        )
    } else {
        "Waiting for samples".to_string()
    };
    let net_scale = nice_ceiling(peak(&series.network_bytes).max(125_000.0));
    let net_card = graph_card(
        "Network",
        net_now,
        net_sub,
        interactive_scaled_line_graph(
            &series.network_bytes,
            NETWORK_COLOR,
            48.0,
            true,
            false,
            GraphUnit::BitsPerSecond,
            net_scale,
            hover_cfg("preview-graph-network"),
            cx,
        ),
    );

    let gpu_now = if let Some(idx) = synced_idx {
        if series.has_gpu {
            format_gpu_percent(Some(series.gpu[idx] as f32))
        } else {
            "—".to_string()
        }
    } else if collected.contains(DataNeeds::GPU) {
        format_gpu_percent(process.gpu_percent)
    } else {
        "…".to_string()
    };
    let gpu_peak = peak(&series.gpu);
    let gpu_sub = if let Some(engine) = &process.gpu_engine {
        engine.clone()
    } else if series.has_gpu {
        format!("Peak {}%", format_percent(gpu_peak as f32))
    } else {
        "Idle".to_string()
    };
    let gpu_scale = nice_ceiling(gpu_peak.max(10.0)).min(100.0);
    let gpu_card = graph_card(
        "GPU",
        gpu_now,
        gpu_sub,
        interactive_scaled_line_graph(
            &series.gpu,
            GPU_COLOR,
            48.0,
            true,
            false,
            GraphUnit::Percent,
            gpu_scale,
            hover_cfg("preview-graph-gpu"),
            cx,
        ),
    );

    // Priority selector (uses #19).
    let current_priority = process.details.priority;
    let priority_targets = data.targets.clone();
    let mut priority_grid = div().flex().flex_row().flex_wrap().gap_1();
    for priority in Priority::ALL {
        let targets = priority_targets.clone();
        let active = current_priority == Some(priority);
        priority_grid = priority_grid.child(flat_button(
            priority_button_id(priority),
            priority.label(),
            active,
            cx.listener(move |this, _, _, cx| {
                this.set_priority_once(targets.clone(), priority, cx);
            }),
        ));
    }

    let priority_section = div()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(0x2a2a2a))
        .bg(rgb(0x181818))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child("Priority"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(DIM))
                        .child(current_priority.map_or("—", Priority::label)),
                ),
        )
        .child(priority_grid);

    // Quick actions (Efficiency mode, End task, Open in Details, Copy details).
    let eff_on = process.efficiency_mode;
    let process_key = process.key;
    let process_copy = process.clone();
    let has_details = shown_tab(Page::Details, &app.layouts.active().content).is_some();

    let mut action_row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_1()
        .child(flat_button(
            "preview-efficiency",
            if eff_on {
                "Efficiency: On"
            } else {
                "Efficiency mode"
            },
            eff_on,
            cx.listener(|this, _, _, cx| this.toggle_selected_efficiency(cx)),
        ))
        .child(flat_action_button(
            "preview-end-task",
            "End task",
            true,
            cx.listener(|this, _, window, cx| this.request_end_selected(window, cx)),
        ));
    if has_details {
        action_row = action_row.child(flat_action_button(
            "preview-open-details",
            "Open in Details",
            true,
            cx.listener(move |this, _, window, cx| this.show_in_details(process_key, window, cx)),
        ));
    }
    action_row = action_row.child(flat_action_button(
        "preview-copy-details",
        "Copy details",
        true,
        cx.listener(move |this, _, _, cx| this.copy_details(&process_copy, cx)),
    ));

    let actions_section = div()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(0x2a2a2a))
        .bg(rgb(0x181818))
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT))
                .child("Actions"),
        )
        .child(action_row);

    let mut badges = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2();
    badges = badges.child(div().text_xs().text_color(rgb(DIM)).child(window_note));
    if let Some(isolation) = process.isolation {
        badges = badges.child(
            div()
                .text_xs()
                .text_color(rgb(if isolation.is_sandboxed() {
                    0x8fd87b
                } else {
                    MUTED
                }))
                .child(isolation.label()),
        );
    }

    let content = div()
        .id("preview-body")
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .gap_2()
        .p_3()
        .child(badges)
        .child(cpu_card)
        .child(ram_card)
        .child(disk_card)
        .child(net_card)
        .child(gpu_card)
        .child(priority_section)
        .child(actions_section);

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .child(scroll_area("preview-scroll-bar", Axis::Vertical, content))
        .into_any_element()
}

fn graph_card(
    title: &'static str,
    value: String,
    subtitle: String,
    graph: AnyElement,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(0x2a2a2a))
        .bg(rgb(0x181818))
        .child(
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT))
                                .child(title),
                        )
                        .child(div().text_xs().text_color(rgb(MUTED)).child(value)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(DIM))
                        .truncate()
                        .child(subtitle),
                ),
        )
        .child(
            div()
                .rounded_sm()
                .overflow_hidden()
                .border_1()
                .border_color(rgb(0x2a2a2a))
                .child(graph),
        )
        .into_any_element()
}

fn priority_button_id(priority: Priority) -> &'static str {
    match priority {
        Priority::Realtime => "preview-prio-realtime",
        Priority::High => "preview-prio-high",
        Priority::AboveNormal => "preview-prio-above",
        Priority::Normal => "preview-prio-normal",
        Priority::BelowNormal => "preview-prio-below",
        Priority::Low => "preview-prio-low",
    }
}

fn peak(series: &[f64]) -> f64 {
    series.iter().copied().fold(0.0_f64, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_targets;
    use tm_core::ProcessHistory;

    #[test]
    fn preview_resize_clamps_and_drags_left_to_widen() {
        assert_eq!(clamp_preview_width(100.0), PREVIEW_MIN_WIDTH);
        assert_eq!(clamp_preview_width(900.0), PREVIEW_MAX_WIDTH);
        assert_eq!(clamp_preview_width(f32::NAN), DEFAULT_PREVIEW_WIDTH);

        let drag = PreviewResizeDrag {
            start_x: px(500.0),
            start_width: 320.0,
            moved: false,
        };
        assert_eq!(drag.width_at(px(501.0)), None);
        // Dragging left by 80px increases preview pane width by 80px.
        assert_eq!(drag.width_at(px(420.0)), Some(400.0));
        // Dragging right past minimum clamps to PREVIEW_MIN_WIDTH.
        assert_eq!(drag.width_at(px(700.0)), Some(PREVIEW_MIN_WIDTH));
    }

    #[test]
    fn preview_series_follows_group_and_single_process_history() {
        let mut p1 = crate::process_table::tests::process(1, 0);
        p1.cpu_percent = 12.0;
        p1.private_working_set_bytes = Some(100 * 1024 * 1024);
        p1.disk_bytes_per_sec = 2048.0;
        p1.network_megabits_per_sec = Some(2.0);
        p1.gpu_percent = Some(15.0);

        let mut p2 = crate::process_table::tests::process(2, 1);
        p2.cpu_percent = 8.0;
        p2.private_working_set_bytes = Some(50 * 1024 * 1024);
        p2.disk_bytes_per_sec = 1024.0;
        p2.network_megabits_per_sec = Some(1.0);
        p2.gpu_percent = Some(5.0);

        let mut history = ProcessHistory::new();
        history.record(&[p1.clone(), p2.clone()], DataNeeds::ALL, 5, 1000);
        history.record(&[p1.clone(), p2.clone()], DataNeeds::ALL, 5, 1000);

        let group_row = FlatProcess {
            process: p1.clone(),
            group_root: p1.key,
            group_size: 2,
            is_root: true,
            depth: 1,
            parent: None,
            has_children: true,
            expanded: false,
            targets: process_targets(&[&p1, &p2]),
            icon: None,
        };
        let combined = history.combined_series(&[p1.key, p2.key]);
        let series = PreviewSeries::from_samples(&combined, &history, &group_row, DataNeeds::ALL);
        assert_eq!(series.cpu, [20.0, 20.0]);
        assert_eq!(
            series.ram,
            [(150 * 1024 * 1024) as f64, (150 * 1024 * 1024) as f64]
        );
        assert_eq!(series.disk, [3072.0, 3072.0]);
        assert!(series.has_network);
        assert_eq!(series.network_bytes, [375_000.0, 375_000.0]);
        assert!(series.has_gpu);
        assert_eq!(series.gpu, [20.0, 20.0]);
    }
}
