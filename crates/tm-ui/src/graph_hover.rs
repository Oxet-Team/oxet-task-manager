//! Interactive graph hover state, synchronized crosshairs, and floating
//! clock-time tooltips for Performance and Processes preview pane graphs.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, InteractiveElement, IntoElement, MouseMoveEvent, ParentElement,
    PathBuilder, Pixels, SharedString, StatefulInteractiveElement, Styled, canvas, div, point, px,
};
use tm_core::{format_bytes, format_percent};

use crate::theme::{ON_ACCENT, rgb, rgba};
use crate::{
    DIM, GraphUnit, SpikeApp, TEXT, format_bytes_per_sec, format_rate_short, graph_label,
    nice_ceiling, paint_canvas_rect,
};

/// Sync group ID shared by all 5 graphs in the Processes preview pane.
pub(crate) const PREVIEW_SYNC_GROUP: u8 = 1;

/// Active pointer hover inside a graph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GraphHover {
    pub graph_id: u64,
    pub sync_group: Option<u8>,
    pub fraction: f32,
    pub local_x: f32,
    pub width: f32,
}

/// Configuration for hover crosshair and tooltip on a graph.
pub(crate) struct GraphHoverConfig<'a> {
    pub graph_id: u64,
    pub element_id: SharedString,
    pub sync_group: Option<u8>,
    pub timestamps: &'a [u32],
    pub active_hover: Option<GraphHover>,
}

/// Stable 64-bit FNV-1a hash for identifying a graph across frames.
pub(crate) fn graph_id_hash(label: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in label.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Current local time as seconds since midnight (`0..86_400`).
pub(crate) fn local_seconds_of_day() -> u32 {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::GetLocalTime;
        let local = unsafe { GetLocalTime() };
        u32::from(local.wHour) * 3600 + u32::from(local.wMinute) * 60 + u32::from(local.wSecond)
    }
    #[cfg(not(windows))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        (secs % 86_400) as u32
    }
}

/// Format seconds since midnight as `HH:MM:SS` (24-hour local clock time).
pub(crate) fn format_clock_time(seconds_of_day: u32) -> String {
    let secs = seconds_of_day % 86_400;
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

/// Nearest sample index for a normalized horizontal hover fraction (`0.0..=1.0`).
pub(crate) fn hover_index(fraction: f32, len: usize) -> Option<usize> {
    if len < 2 || !fraction.is_finite() {
        return None;
    }
    let idx = (fraction.clamp(0.0, 1.0) * (len - 1) as f32).round() as usize;
    Some(idx.min(len - 1))
}

/// Format a hovered graph value with high precision for tooltips.
pub(crate) fn format_hover_value(unit: GraphUnit, value: f64) -> String {
    match unit {
        GraphUnit::Percent => format!("{}%", format_percent(value.max(0.0) as f32)),
        GraphUnit::Bytes => format_bytes(value.max(0.0) as u64),
        GraphUnit::BytesPerSecond => format_bytes_per_sec(value),
        GraphUnit::BitsPerSecond => format_rate_short(value),
    }
}

/// Whether the floating tooltip should flip to the left side of the crosshair
/// so it never clips past the right edge of the graph.
pub(crate) fn tooltip_on_left(x: f32, width: f32) -> bool {
    width > 0.0 && x >= width * 0.52
}

/// Interactive line graph with auto-scale (matching `line_graph`) plus hover
/// crosshair, highlighted sample dot, and floating clock-time tooltip.
#[allow(clippy::too_many_arguments)]
pub(crate) fn interactive_line_graph(
    series: &[f64],
    accent: u32,
    height: f32,
    grid: bool,
    labels: bool,
    unit: GraphUnit,
    floor_max: f64,
    hover: GraphHoverConfig<'_>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let max_value = series.iter().copied().fold(0.0_f64, f64::max);
    let scale = match unit {
        GraphUnit::Percent => 100.0,
        _ => nice_ceiling(max_value.max(floor_max)),
    };
    interactive_scaled_line_graph(series, accent, height, grid, labels, unit, scale, hover, cx)
}

/// Interactive line graph with an explicit Y-axis ceiling.
#[allow(clippy::too_many_arguments)]
pub(crate) fn interactive_scaled_line_graph(
    series: &[f64],
    accent: u32,
    height: f32,
    grid: bool,
    labels: bool,
    unit: GraphUnit,
    scale: f64,
    hover: GraphHoverConfig<'_>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let values: Vec<f32> = series
        .iter()
        .map(|value| (value / scale).clamp(0.0, 1.0) as f32)
        .collect();
    let count = values.len();

    let graph_id = hover.graph_id;
    let sync_group = hover.sync_group;
    let direct_hover = hover.active_hover.filter(|h| h.graph_id == graph_id);
    let active_crosshair = direct_hover.or_else(|| {
        let group = sync_group?;
        hover.active_hover.filter(|h| h.sync_group == Some(group))
    });
    let hovered_index = active_crosshair.and_then(|h| hover_index(h.fraction, count));

    let accent_color = rgb(accent);
    let fill_color = rgba((accent << 8) | 0x28);
    let grid_color = rgb(0x252525);
    let baseline_color = rgb(0x303030);
    let crosshair_color = rgb(0x6a6a6a);
    let dot_inner_color = rgb(ON_ACCENT);

    let bounds_cell: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
    let prepaint_bounds = Rc::clone(&bounds_cell);
    let move_bounds = Rc::clone(&bounds_cell);

    let mut wrapper = div()
        .id(hover.element_id)
        .relative()
        .w_full()
        .h(px(height))
        .bg(rgb(0x151515))
        .overflow_hidden()
        .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
            let bounds = move_bounds.get();
            let width = bounds.size.width.as_f32();
            if width <= 1.0 {
                return;
            }
            let local_x = (event.position.x - bounds.origin.x)
                .as_f32()
                .clamp(0.0, width);
            let fraction = (local_x / width).clamp(0.0, 1.0);
            let next = GraphHover {
                graph_id,
                sync_group,
                fraction,
                local_x,
                width,
            };
            if this.graph_hover != Some(next) {
                this.graph_hover = Some(next);
                cx.notify();
            }
        }))
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if !*hovered && this.graph_hover.is_some_and(|h| h.graph_id == graph_id) {
                this.graph_hover = None;
                cx.notify();
            }
        }));

    wrapper = wrapper.child(
        canvas(
            move |bounds, _, _| {
                prepaint_bounds.set(bounds);
            },
            move |bounds, _, window, _| {
                let width = bounds.size.width.as_f32();
                let height = bounds.size.height.as_f32();
                let left = bounds.origin.x.as_f32();
                let top = bounds.origin.y.as_f32();
                if width <= 0.0 || height <= 0.0 {
                    return;
                }
                if grid {
                    for step in 1..4 {
                        paint_canvas_rect(
                            window,
                            left,
                            top + height * step as f32 / 4.0,
                            width,
                            1.0,
                            grid_color,
                        );
                    }
                    for step in 1..6 {
                        paint_canvas_rect(
                            window,
                            left + width * step as f32 / 6.0,
                            top,
                            1.0,
                            height,
                            grid_color,
                        );
                    }
                    paint_canvas_rect(window, left, top + height - 1.0, width, 1.0, baseline_color);
                }
                if values.len() < 2 {
                    return;
                }
                let count = values.len();
                let plot_top = top + 4.0;
                let plot_height = (height - 8.0).max(1.0);
                let sample = |index: usize| -> gpui::Point<Pixels> {
                    let x = left + width * index as f32 / (count - 1) as f32;
                    let y = plot_top + plot_height * (1.0 - values[index].clamp(0.0, 1.0));
                    point(px(x), px(y))
                };
                let mut area = PathBuilder::fill();
                area.move_to(point(px(left), px(top + height)));
                for index in 0..count {
                    area.line_to(sample(index));
                }
                area.line_to(point(px(left + width), px(top + height)));
                area.close();
                if let Ok(path) = area.build() {
                    window.paint_path(path, fill_color);
                }
                let mut line = PathBuilder::stroke(px(1.7));
                line.move_to(sample(0));
                for index in 1..count {
                    line.line_to(sample(index));
                }
                if let Ok(path) = line.build() {
                    window.paint_path(path, accent_color);
                }
                let last = sample(count - 1);
                paint_canvas_rect(
                    window,
                    last.x.as_f32() - 2.5,
                    last.y.as_f32() - 2.5,
                    5.0,
                    5.0,
                    accent_color,
                );

                if let Some(idx) = hovered_index {
                    let pt = sample(idx);
                    paint_canvas_rect(window, pt.x.as_f32(), top, 1.0, height, crosshair_color);
                    paint_canvas_rect(
                        window,
                        pt.x.as_f32() - 3.5,
                        pt.y.as_f32() - 3.5,
                        7.0,
                        7.0,
                        accent_color,
                    );
                    paint_canvas_rect(
                        window,
                        pt.x.as_f32() - 1.5,
                        pt.y.as_f32() - 1.5,
                        3.0,
                        3.0,
                        dot_inner_color,
                    );
                }
            },
        )
        .size_full(),
    );

    if labels {
        let top_label = graph_label(unit, scale);
        let mid_label = graph_label(unit, scale * 0.5);
        wrapper = wrapper
            .child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .left(px(6.0))
                    .text_xs()
                    .text_color(rgb(DIM))
                    .child(top_label),
            )
            .child(
                div()
                    .absolute()
                    .top(px((height * 0.5) - 8.0))
                    .left(px(6.0))
                    .text_xs()
                    .text_color(rgb(DIM))
                    .child(mid_label),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(2.0))
                    .left(px(6.0))
                    .text_xs()
                    .text_color(rgb(DIM))
                    .child(graph_label(unit, 0.0)),
            );
    }

    if let (Some(active), Some(idx)) = (active_crosshair, hovered_index) {
        let is_direct = direct_hover.is_some();
        let value_text = format_hover_value(unit, series[idx]);
        let time_text = hover
            .timestamps
            .get(idx)
            .copied()
            .map(format_clock_time)
            .unwrap_or_else(|| "—".to_string());
        let snapped_x = active.width * idx as f32 / (count - 1) as f32;
        let mut tooltip = div()
            .absolute()
            .top(px(4.0))
            .px_2()
            .py(px(2.0))
            .rounded_sm()
            .bg(rgb(0x2b2b2b))
            .border_1()
            .border_color(rgb(0x3a3a3a))
            .shadow_sm()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .text_xs()
            .whitespace_nowrap()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(value_text),
            );
        if is_direct {
            tooltip = tooltip
                .child(div().text_color(rgb(DIM)).child("·"))
                .child(div().text_color(rgb(DIM)).child(time_text));
        }

        if tooltip_on_left(snapped_x, active.width) {
            let right_offset = (active.width - snapped_x + 8.0).max(4.0);
            tooltip = tooltip.right(px(right_offset));
        } else {
            let left_offset = (snapped_x + 8.0).max(4.0);
            tooltip = tooltip.left(px(left_offset));
        }
        wrapper = wrapper.child(tooltip);
    }

    wrapper.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_time_formats_as_hh_mm_ss_and_wraps_midnight() {
        assert_eq!(format_clock_time(0), "00:00:00");
        assert_eq!(format_clock_time(9 * 3600 + 42 * 60 + 18), "09:42:18");
        assert_eq!(format_clock_time(86_399), "23:59:59");
        assert_eq!(format_clock_time(86_405), "00:00:05");
    }

    #[test]
    fn hover_index_maps_fraction_to_nearest_sample() {
        assert_eq!(hover_index(0.5, 0), None);
        assert_eq!(hover_index(0.5, 1), None);
        assert_eq!(hover_index(0.0, 60), Some(0));
        assert_eq!(hover_index(1.0, 60), Some(59));
        assert_eq!(hover_index(0.5, 3), Some(1));
        assert_eq!(hover_index(-0.5, 10), Some(0));
        assert_eq!(hover_index(1.5, 10), Some(9));
    }

    #[test]
    fn hover_values_format_for_every_unit() {
        assert_eq!(format_hover_value(GraphUnit::Percent, 32.8), "32.8%");
        assert_eq!(
            format_hover_value(GraphUnit::Bytes, 2.0 * 1024.0 * 1024.0),
            "2.00 MiB"
        );
        assert_eq!(
            format_hover_value(GraphUnit::BytesPerSecond, 5_400_000.0),
            "5.4 MB/s"
        );
        assert_eq!(
            format_hover_value(GraphUnit::BitsPerSecond, 125_000.0 * 2.5),
            "2.5 Mbps"
        );
    }

    #[test]
    fn tooltip_flips_to_left_past_midpoint() {
        assert!(!tooltip_on_left(50.0, 300.0));
        assert!(tooltip_on_left(200.0, 300.0));
        assert!(!tooltip_on_left(0.0, 0.0));
    }
}
