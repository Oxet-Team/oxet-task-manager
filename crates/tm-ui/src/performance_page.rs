//! Performance: the devices and the parts of their pages that the layout shows.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, canvas, div, px,
};
use tm_core::{
    Area, DeviceKind, DeviceRef, GraphSize, ListSide, PartSpec, PerformanceSetup, Scope,
    SystemSnapshot, device_refs, format_bytes, format_percent, format_percent_header,
};

use crate::customize::{
    Flow, Zone, add_chip, add_here, customize_row, device_spot, editable, editable_device,
    keep_block_in_view, popup, popup_row, with_part_menu, with_zone_menu,
};
use crate::graph_hover::{GraphHoverConfig, graph_id_hash, interactive_line_graph};
use crate::layout_switcher::{page_title, title_switcher};
use crate::scroll_bar::scroll_bars;
use crate::theme::rgb;
use crate::toolbar::{ButtonLook, ToolButton, editable_toolbar, part_icon, tool_button};
use crate::{
    DIM, GraphUnit, MEMORY_COLOR, MUTED, ResourceHistories, ResourceItem, ResourceKey,
    ResourceKind, SpikeApp, TEXT, build_resource_items, flat_action_button, format_bytes_per_sec,
    format_link_speed, format_rate_short, format_speed_ghz, format_uptime, has_extra_adapters,
    line_graph, paint_canvas_rect,
};

/// A present device: how layouts know it, and what is drawn for it.
pub(crate) struct Device {
    pub reference: DeviceRef,
    pub item: ResourceItem,
}

/// Right-click menu of a device outside Customize mode.
#[derive(Clone)]
pub(crate) struct DeviceMenu {
    id: String,
    kind: DeviceKind,
    title: String,
    at: gpui::Point<gpui::Pixels>,
    /// Where something added from this menu goes.
    index: usize,
}

fn devices(system: &SystemSnapshot) -> Vec<Device> {
    // Both lists are in the default order.
    device_refs(&system.devices)
        .into_iter()
        .zip(build_resource_items(system))
        .map(|(reference, item)| Device { reference, item })
        .collect()
}

fn arranged(setup: &PerformanceSetup, mut devices: Vec<Device>) -> Vec<Device> {
    let references: Vec<DeviceRef> = devices
        .iter()
        .map(|device| device.reference.clone())
        .collect();
    setup
        .arrange(&references)
        .into_iter()
        .filter_map(|id| {
            let index = devices
                .iter()
                .position(|device| device.reference.id == id)?;
            Some(devices.swap_remove(index))
        })
        .collect()
}

/// Side the device list is on, once "Automatic" is worked out.
fn list_side(side: ListSide, small: bool) -> ListSide {
    match side {
        ListSide::Automatic if small => ListSide::Top,
        ListSide::Automatic => ListSide::Left,
        side => side,
    }
}

fn graph_height(base: f32, size: GraphSize) -> f32 {
    match size {
        GraphSize::Small => base * 0.6,
        GraphSize::Medium => base,
        GraphSize::Large => base * 1.6,
    }
}

impl SpikeApp {
    pub(crate) fn performance(&self) -> &PerformanceSetup {
        &self.layouts.active().content.performance
    }

    /// Every device that is present, shown or not.
    pub(crate) fn present_devices(&self) -> Vec<Device> {
        self.snapshot
            .as_ref()
            .map(|snapshot| devices(&snapshot.system))
            .unwrap_or_default()
    }

    pub(crate) fn present_refs(&self) -> Vec<DeviceRef> {
        self.snapshot
            .as_ref()
            .map(|snapshot| device_refs(&snapshot.system.devices))
            .unwrap_or_default()
    }

    /// Shown devices, in order.
    pub(crate) fn shown_devices(&self) -> Vec<Device> {
        arranged(self.performance(), self.present_devices())
    }

    /// The device whose page is open: the chosen one, or else the first.
    pub(crate) fn open_device(&self) -> Option<Device> {
        let mut devices = self.shown_devices();
        let index = devices
            .iter()
            .position(|device| device.item.key == self.selected_resource)
            .unwrap_or(0);
        (index < devices.len()).then(|| devices.swap_remove(index))
    }

    /// Change the Performance page. An undo step while customizing.
    pub(crate) fn change_performance(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut PerformanceSetup),
    ) {
        if self.customizing() {
            self.edit_layout(cx, |layouts| {
                layouts.set_performance(change);
                Ok(())
            });
        } else {
            self.update_layouts(cx, |layouts| layouts.set_performance(change));
        }
    }

    pub(crate) fn select_resource(&mut self, key: ResourceKey, cx: &mut Context<Self>) {
        let changed = self.selected_resource != key;
        self.selected_resource = key;
        if self.performance().view_all {
            self.change_performance(cx, |page| page.view_all = false);
        } else if changed {
            self.persist_preferences(cx);
            cx.notify();
        }
    }

    pub(crate) fn toggle_view_all(&mut self, cx: &mut Context<Self>) {
        self.change_performance(cx, |page| page.view_all = !page.view_all);
    }

    pub(crate) fn toggle_all_adapters(&mut self, cx: &mut Context<Self>) {
        self.change_performance(cx, |page| {
            page.show_all_adapters = !page.show_all_adapters;
        });
    }

    pub(crate) fn cycle_resource(&mut self, delta: isize, cx: &mut Context<Self>) {
        let devices = self.shown_devices();
        if devices.is_empty() {
            return;
        }
        let current = devices
            .iter()
            .position(|device| device.item.key == self.selected_resource)
            .unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(devices.len() as isize) as usize;
        self.select_resource(devices[next].item.key.clone(), cx);
    }

    pub(crate) fn select_resource_by_index(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(device) = self.shown_devices().get(index) {
            self.select_resource(device.item.key.clone(), cx);
        }
    }

    fn quick_hide_device(&mut self, menu: &DeviceMenu, whole_kind: bool, cx: &mut Context<Self>) {
        self.device_menu = None;
        let present = self.present_refs();
        let (label, id, kind) = (menu.title.clone(), menu.id.clone(), menu.kind);
        if whole_kind {
            let notice = format!("All {} hidden.", kind.plural());
            self.quick_edit(&notice, cx, |layouts| layouts.hide_kind(kind, &present));
        } else {
            let notice = format!("{label} hidden.");
            self.quick_edit(&notice, cx, |layouts| layouts.hide_device(&id, &present));
        }
    }
}

/// Right-click menu of a device outside Customize mode.
pub(crate) fn device_menu(
    app: &SpikeApp,
    viewport: gpui::Size<gpui::Pixels>,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let menu = app.device_menu.clone()?;
    let several = !matches!(menu.kind, DeviceKind::Cpu | DeviceKind::Ram);
    let (one, all) = (menu.clone(), menu.clone());
    let own = if several { 100.0 } else { 70.0 };
    let room = viewport.height.as_f32() - own - 24.0;
    let (add, add_height) = add_here(app, Zone::Devices, menu.index, false, room, cx);
    let content = div()
        .id("device-menu")
        .child(
            popup_row("device-menu-hide")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.quick_hide_device(&one, false, cx)),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .truncate()
                        .child(format!("Hide {}", menu.title)),
                ),
        )
        .children(several.then(|| {
            popup_row("device-menu-hide-all")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.quick_hide_device(&all, true, cx)),
                )
                .child(format!("Hide all {}", menu.kind.plural()))
        }))
        .children(add)
        .child(customize_row(app, cx));
    Some(popup(menu.at, own + add_height, viewport, content, cx))
}

fn unit_for_item(item: &ResourceItem) -> (GraphUnit, f64) {
    match &item.kind {
        ResourceKind::Network(_) => (GraphUnit::BitsPerSecond, 125.0),
        _ => (GraphUnit::Percent, 100.0),
    }
}

fn perf_resource_row(
    item: &ResourceItem,
    active: bool,
    mini_series: &[f64],
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let key = item.key.clone();
    let (unit, floor) = unit_for_item(item);
    let mut info = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .gap_0()
        .pl(px(11.0))
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(if active { TEXT } else { MUTED }))
                .truncate()
                .child(item.title.clone()),
        );
    if !item.detail.is_empty() {
        info = info.child(
            div()
                .text_xs()
                .text_color(rgb(DIM))
                .truncate()
                .child(item.detail.clone()),
        );
    }
    info = info.child(
        div()
            .text_xs()
            .text_color(rgb(if active { item.accent } else { DIM }))
            .truncate()
            .child(item.current.clone()),
    );
    div()
        .id(SharedString::from(format!(
            "perf-tab-{}",
            item.key.pref_value()
        )))
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(68.0))
        .w_full()
        .pr(px(8.0))
        .cursor_pointer()
        .aria_label(item.title.clone())
        .bg(rgb(if active { 0x202830 } else { 0x181818 }))
        .hover(|s| s.bg(rgb(0x1f2328)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                this.select_resource(key.clone(), cx);
                window.focus(&this.focus, cx);
            }),
        )
        .child(
            div()
                .absolute()
                .left(px(0.0))
                .top_0()
                .bottom_0()
                .w(px(3.0))
                .bg(rgb(if active { item.accent } else { 0x181818 })),
        )
        .child(info)
        .child(
            div()
                .w(px(78.0))
                .h(px(36.0))
                .flex_shrink_0()
                .child(line_graph(
                    mini_series,
                    item.accent,
                    36.0,
                    false,
                    false,
                    unit,
                    floor,
                )),
        )
        .into_any_element()
}

fn perf_tab_pill(item: &ResourceItem, active: bool, cx: &mut Context<SpikeApp>) -> AnyElement {
    let key = item.key.clone();
    div()
        .id(SharedString::from(format!(
            "perf-tab-mini-{}",
            item.key.pref_value()
        )))
        .flex()
        .flex_1()
        .min_w(px(96.0))
        .h_full()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_0()
        .px_1()
        .cursor_pointer()
        .aria_label(item.title.clone())
        .bg(rgb(if active { 0x202830 } else { 0x181818 }))
        .border_b_2()
        .border_color(rgb(if active { item.accent } else { 0x181818 }))
        .hover(|s| s.bg(rgb(0x1f2328)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                this.select_resource(key.clone(), cx);
                window.focus(&this.focus, cx);
            }),
        )
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(if active { TEXT } else { MUTED }))
                .truncate()
                .child(item.title.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(if active { item.accent } else { DIM }))
                .truncate()
                .child(item.current.clone()),
        )
        .into_any_element()
}

fn memory_composition_bar(system: &SystemSnapshot) -> AnyElement {
    let total = system.physical_total_bytes.max(1);
    let used_fraction =
        (system.physical_used_bytes.min(total) as f64 / total as f64).clamp(0.0, 1.0) as f32;
    let available = total.saturating_sub(system.physical_used_bytes);
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w_full()
        .child(
            div()
                .w_full()
                .h(px(10.0))
                .bg(rgb(0x242424))
                .border_1()
                .border_color(rgb(0x343434))
                .child(
                    canvas(
                        move |_, _, _| {},
                        move |bounds, _, window, _| {
                            let left = bounds.origin.x.as_f32();
                            let top = bounds.origin.y.as_f32();
                            let width = bounds.size.width.as_f32();
                            let height = bounds.size.height.as_f32();
                            paint_canvas_rect(
                                window,
                                left,
                                top,
                                width * used_fraction,
                                height,
                                rgb(MEMORY_COLOR),
                            );
                        },
                    )
                    .size_full(),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_4()
                .text_xs()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(8.0)).h(px(8.0)).bg(rgb(MEMORY_COLOR)))
                        .child(div().text_color(rgb(MUTED)).child(format!(
                            "In use {}",
                            format_bytes(system.physical_used_bytes)
                        ))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(8.0)).h(px(8.0)).bg(rgb(0x3a3a3a)))
                        .child(
                            div()
                                .text_color(rgb(MUTED))
                                .child(format!("Available {}", format_bytes(available))),
                        ),
                ),
        )
        .into_any_element()
}

fn resource_stats(
    system: &SystemSnapshot,
    histories: &ResourceHistories,
    item: &ResourceItem,
) -> Vec<(String, String)> {
    let devices = &system.devices;
    let series = histories.main_series(&item.key);
    let peak = series.iter().copied().fold(0.0_f64, f64::max);
    let average = if series.is_empty() {
        0.0
    } else {
        series.iter().sum::<f64>() / series.len() as f64
    };
    let peak_text = if matches!(item.kind, ResourceKind::Network(_)) {
        format_rate_short(peak)
    } else {
        format!("{peak:.0}%")
    };
    let average_text = if matches!(item.kind, ResourceKind::Network(_)) {
        format_rate_short(average)
    } else {
        format!("{average:.0}%")
    };
    let mut stats: Vec<(String, String)> = Vec::new();
    match &item.kind {
        ResourceKind::Cpu => {
            let cpu = &devices.cpu;
            stats.push((
                "Utilization".into(),
                format!("{}%", format_percent(system.cpu_percent)),
            ));
            stats.push((
                "Speed".into(),
                cpu.current_speed_mhz
                    .filter(|value| *value > 0)
                    .map(format_speed_ghz)
                    .unwrap_or_else(|| "—".into()),
            ));
            stats.push((
                "Base speed".into(),
                if cpu.base_speed_mhz > 0 {
                    format_speed_ghz(cpu.base_speed_mhz)
                } else {
                    "-".into()
                },
            ));
            stats.push(("Sockets".into(), cpu.sockets.max(1).to_string()));
            stats.push(("Cores".into(), cpu.cores.to_string()));
            stats.push((
                "Logical processors".into(),
                cpu.logical_processors
                    .max(system.logical_processor_count)
                    .to_string(),
            ));
            stats.push((
                "Virtualization".into(),
                match cpu.virtualization_enabled {
                    Some(true) => "Enabled".into(),
                    Some(false) => "Disabled".into(),
                    None => "—".into(),
                },
            ));
            stats.push(("Processes".into(), system.process_count.to_string()));
            stats.push(("Threads".into(), system.thread_count.to_string()));
            stats.push(("Handles".into(), system.handle_count.to_string()));
            stats.push(("Up time".into(), format_uptime(cpu.uptime_seconds)));
        }
        ResourceKind::Memory => {
            let total = system.physical_total_bytes;
            let used = system.physical_used_bytes;
            stats.push((
                "In use".into(),
                format!(
                    "{} / {} ({}%)",
                    format_bytes(used),
                    format_bytes(total),
                    format_percent(system.memory_used_percent())
                ),
            ));
            stats.push(("Available".into(), format_bytes(total.saturating_sub(used))));
            stats.push((
                "Committed".into(),
                format!(
                    "{} / {}",
                    format_bytes(system.commit_used_bytes),
                    format_bytes(system.commit_limit_bytes)
                ),
            ));
            stats.push((
                "Commit charge".into(),
                format!("{}%", format_percent(system.commit_used_percent())),
            ));
            stats.push((
                "Cached".into(),
                devices
                    .memory_cached_bytes
                    .map(format_bytes)
                    .unwrap_or_else(|| "—".into()),
            ));
            stats.push((
                "Modified".into(),
                devices
                    .memory_modified_bytes
                    .map(format_bytes)
                    .unwrap_or_else(|| "—".into()),
            ));
            stats.push((
                "Standby".into(),
                devices
                    .memory_standby_bytes
                    .map(format_bytes)
                    .unwrap_or_else(|| "—".into()),
            ));
        }
        ResourceKind::Disk(disk) => {
            stats.push((
                "Active time".into(),
                format_percent_header(disk.active_percent),
            ));
            stats.push((
                "Capacity".into(),
                disk.capacity_bytes
                    .map(format_bytes)
                    .unwrap_or_else(|| "—".into()),
            ));
            stats.push((
                "Free space".into(),
                disk.free_bytes
                    .map(format_bytes)
                    .unwrap_or_else(|| "—".into()),
            ));
            stats.push((
                "Model".into(),
                if disk.model.is_empty() {
                    "—".into()
                } else {
                    disk.model.clone()
                },
            ));
            stats.push((
                "Type".into(),
                format!("{} ({})", disk.media_type, disk.bus_type),
            ));
            stats.push((
                "Read".into(),
                format_bytes_per_sec(disk.read_bytes_per_sec.unwrap_or(0.0)),
            ));
            stats.push((
                "Write".into(),
                format_bytes_per_sec(disk.write_bytes_per_sec.unwrap_or(0.0)),
            ));
        }
        ResourceKind::Network(network) => {
            stats.push((
                "Send".into(),
                format_rate_short(network.send_bytes_per_sec.unwrap_or(0.0)),
            ));
            stats.push((
                "Receive".into(),
                format_rate_short(network.receive_bytes_per_sec.unwrap_or(0.0)),
            ));
            stats.push((
                "Link speed".into(),
                network
                    .link_speed_bps
                    .map(format_link_speed)
                    .unwrap_or_else(|| "—".into()),
            ));
            stats.push((
                "Adapter".into(),
                if network.description.is_empty() {
                    network.name.clone()
                } else {
                    network.description.clone()
                },
            ));
            stats.push(("Status".into(), network.status.clone()));
            stats.push((
                "Utilization".into(),
                format_percent_header(network.utilization_percent),
            ));
        }
        ResourceKind::Gpu(gpu) => {
            stats.push((
                "Utilization".into(),
                format_percent_header(gpu.utilization_percent),
            ));
            stats.push((
                "Dedicated RAM".into(),
                match gpu.dedicated_memory_used_bytes {
                    Some(used) => format!(
                        "{} / {}",
                        format_bytes(used),
                        gpu.dedicated_memory_limit_bytes
                            .map(format_bytes)
                            .unwrap_or_else(|| "—".into())
                    ),
                    None => "—".into(),
                },
            ));
            stats.push((
                "Shared RAM".into(),
                match gpu.shared_memory_used_bytes {
                    Some(used) => format!(
                        "{} / {}",
                        format_bytes(used),
                        gpu.shared_memory_limit_bytes
                            .map(format_bytes)
                            .unwrap_or_else(|| "—".into())
                    ),
                    None => "—".into(),
                },
            ));
            stats.push((
                "Driver".into(),
                gpu.driver_version.clone().unwrap_or_else(|| "—".into()),
            ));
            stats.push(("Adapter".into(), gpu.name.clone()));
        }
    }
    stats.push(("Peak (60 samples)".into(), peak_text));
    stats.push(("Average (60 samples)".into(), average_text));
    stats
}

#[allow(clippy::too_many_arguments)]
fn small_graph_panel(
    app: &SpikeApp,
    graph_key: &str,
    label: &str,
    current: &str,
    series: &[f64],
    accent: u32,
    unit: GraphUnit,
    floor_max: f64,
    height: f32,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let timestamps = app.history.timestamps_for(series.len(), app.refresh_ms);
    let hover = GraphHoverConfig {
        graph_id: graph_id_hash(graph_key),
        element_id: SharedString::from(graph_key.to_string()),
        sync_group: None,
        timestamps: &timestamps,
        active_hover: app.graph_hover,
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .gap_1()
        .p_2()
        .border_1()
        .border_color(rgb(0x343434))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .truncate()
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(accent))
                        .child(current.to_string()),
                ),
        )
        .child(interactive_line_graph(
            series, accent, height, true, false, unit, floor_max, hover, cx,
        ))
        .into_any_element()
}

fn performance_tile(
    app: &SpikeApp,
    item: &ResourceItem,
    histories: &ResourceHistories,
    active: bool,
    compact: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let (unit, floor) = unit_for_item(item);
    let series = histories.main_series(&item.key);
    let key = item.key.clone();
    let footer = if item.detail.is_empty() {
        item.current.clone()
    } else {
        item.detail.clone()
    };
    div()
        .id(SharedString::from(format!(
            "perf-tile-{}",
            item.key.pref_value()
        )))
        .flex()
        .flex_col()
        .w_full()
        .gap_2()
        .p_3()
        .bg(rgb(0x1a1a1a))
        .border_1()
        .border_color(rgb(if active { 0x3f6f9f } else { 0x2a2a2a }))
        .cursor_pointer()
        .aria_label(item.title.clone())
        .hover(|s| s.border_color(rgb(0x3f5266)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                this.select_resource(key.clone(), cx);
                window.focus(&this.focus, cx);
            }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .w(px(8.0))
                                .h(px(8.0))
                                .flex_shrink_0()
                                .bg(rgb(item.accent)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT))
                                .truncate()
                                .child(item.title.clone()),
                        ),
                )
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(item.accent))
                        .child(item.big_value.clone()),
                ),
        )
        .child(
            div()
                .w_full()
                .border_1()
                .border_color(rgb(0x242424))
                .child({
                    let graph_key = format!("perf-tile-graph-{}", item.key.pref_value());
                    let timestamps = histories.timestamps_for(series.len(), app.refresh_ms);
                    let hover = GraphHoverConfig {
                        graph_id: graph_id_hash(&graph_key),
                        element_id: SharedString::from(graph_key),
                        sync_group: None,
                        timestamps: &timestamps,
                        active_hover: app.graph_hover,
                    };
                    interactive_line_graph(
                        &series,
                        item.accent,
                        if compact { 92.0 } else { 116.0 },
                        true,
                        true,
                        unit,
                        floor,
                        hover,
                        cx,
                    )
                }),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(DIM))
                .truncate()
                .child(footer),
        )
        .into_any_element()
}

/// A device in the list or a tile: editable while customizing, and hideable
/// with a right-click otherwise.
fn device_entry(
    app: &SpikeApp,
    index: usize,
    device: &Device,
    flow: Flow,
    body: AnyElement,
    cx: &mut Context<SpikeApp>,
) -> gpui::Div {
    if app.customizing() {
        return div().child(editable_device(app, index, device, flow, body, cx).w_full());
    }
    let spot = device_spot(app, index);
    let (id, kind) = (device.reference.id.clone(), device.reference.kind);
    let title = device.item.title.clone();
    div().relative().child(body).child(spot).on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.device_menu = Some(DeviceMenu {
                id: id.clone(),
                kind,
                title: title.clone(),
                at: event.position,
                index: this.index_at(Zone::Devices, event.position),
            });
            cx.notify();
        }),
    )
}

/// A block of the page with a strip to drag or remove it while customizing.
fn block(
    app: &SpikeApp,
    spec: &'static PartSpec,
    flow: Flow,
    body: AnyElement,
    cx: &mut Context<SpikeApp>,
) -> gpui::Div {
    let holder = div().flex().flex_col().min_w(px(0.0)).gap_1();
    if app.customizing() {
        let strip = editable(app, spec, flow, spec.label.into_any_element(), cx)
            .h(px(24.0))
            .text_xs();
        holder
            .relative()
            .child(strip)
            .child(body)
            .children(keep_block_in_view(app, spec))
    } else {
        with_part_menu(app, spec.area, spec.id, holder.child(body), cx)
    }
}

fn heading(item: &ResourceItem) -> AnyElement {
    let name = div()
        .flex()
        .flex_col()
        .gap_1()
        .flex_1()
        .min_w(px(0.0))
        .child(
            div()
                .text_2xl()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT))
                .child(item.title.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(DIM))
                .truncate()
                .child(item.subtitle.clone()),
        );
    let value = div()
        .flex()
        .flex_col()
        .items_end()
        .flex_shrink_0()
        .child(
            div()
                .text_2xl()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(item.accent))
                .child(item.big_value.clone()),
        )
        .child(div().text_xs().text_color(rgb(DIM)).child("Current"));
    div()
        .flex()
        .flex_row()
        .items_end()
        .justify_between()
        .gap_4()
        .w_full()
        .child(name)
        .child(value)
        .into_any_element()
}

fn core_graphs(
    app: &SpikeApp,
    system: &SystemSnapshot,
    histories: &ResourceHistories,
    item: &ResourceItem,
    per_row: usize,
    height: f32,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let cores = &system.devices.cpu.per_core_percent;
    let mut grid = div().flex().flex_col().gap_2().w_full();
    for (row_index, chunk) in cores.chunks(per_row).enumerate() {
        let mut row = div().flex().flex_row().gap_2().w_full();
        for (offset, current) in chunk.iter().enumerate() {
            let core = row_index * per_row + offset;
            let series: Vec<f64> = histories
                .cpu_cores
                .get(core)
                .map(|series| series.iter().copied().collect())
                .unwrap_or_default();
            row = row.child(small_graph_panel(
                app,
                &format!("perf-core-graph-{core}"),
                &format!("CPU {core}"),
                &format!("{}%", format_percent(*current)),
                &series,
                item.accent,
                GraphUnit::Percent,
                100.0,
                height,
                cx,
            ));
        }
        for _ in chunk.len()..per_row {
            row = row.child(div().flex_1());
        }
        grid = grid.child(row);
    }
    grid.into_any_element()
}

/// One of the small graphs of a disk, adapter or GPU.
#[allow(clippy::too_many_arguments)]
fn small_graph(
    app: &SpikeApp,
    id: &str,
    label: &str,
    histories: &ResourceHistories,
    item: &ResourceItem,
    height: f32,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let bytes = |value: Option<u64>| value.map_or_else(|| "—".to_string(), format_bytes);
    let (series, current, unit, floor) = match &item.kind {
        ResourceKind::Disk(disk) => {
            let history = histories.disks.get(&disk.index)?;
            let (series, rate) = match id {
                "read" => (&history.read, disk.read_bytes_per_sec),
                _ => (&history.write, disk.write_bytes_per_sec),
            };
            let current = format_bytes_per_sec(rate.unwrap_or(0.0));
            (series, current, GraphUnit::BytesPerSecond, 1024.0 * 1024.0)
        }
        ResourceKind::Network(network) => {
            let history = histories.networks.get(&network.key)?;
            let (series, rate) = match id {
                "send" => (&history.send, network.send_bytes_per_sec),
                _ => (&history.receive, network.receive_bytes_per_sec),
            };
            let current = format_rate_short(rate.unwrap_or(0.0));
            (series, current, GraphUnit::BitsPerSecond, 125.0)
        }
        ResourceKind::Gpu(gpu) => {
            let history = histories.gpus.get(&gpu.key)?;
            let (series, used) = match id {
                "dedicated" => (&history.dedicated, gpu.dedicated_memory_used_bytes),
                _ => (&history.shared, gpu.shared_memory_used_bytes),
            };
            let floor = 1024.0 * 1024.0 * 64.0;
            (series, bytes(used), GraphUnit::Bytes, floor)
        }
        ResourceKind::Cpu | ResourceKind::Memory => return None,
    };
    let series: Vec<f64> = series.iter().copied().collect();
    Some(small_graph_panel(
        app,
        &format!("perf-sub-graph-{}-{id}", item.key.pref_value()),
        label,
        &current,
        &series,
        item.accent,
        unit,
        floor,
        height,
        cx,
    ))
}

fn numbers(
    app: &SpikeApp,
    kind: DeviceKind,
    system: &SystemSnapshot,
    item: &ResourceItem,
    parts: &[&'static PartSpec],
    per_row: usize,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let values = resource_stats(system, &app.history, item);
    let mut rows = div().flex().flex_col().w_full().gap_4().pt_1();
    for chunk in parts.chunks(per_row) {
        let mut row = div().flex().flex_row().w_full().gap_5();
        for spec in chunk {
            let value = values
                .iter()
                .find(|(label, _)| label == spec.label)
                .map_or_else(|| "—".to_string(), |(_, value)| value.clone());
            let body = div()
                .flex()
                .flex_col()
                .min_w(px(0.0))
                .gap_1()
                .child(div().text_xs().text_color(rgb(DIM)).child(spec.label))
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child(value),
                )
                .into_any_element();
            row = row.child(if app.customizing() {
                editable(app, spec, Flow::Row, body, cx)
                    .flex_1()
                    .min_w(px(0.0))
                    .into_any_element()
            } else {
                with_part_menu(
                    app,
                    spec.area,
                    spec.id,
                    div().flex_1().min_w(px(0.0)).child(body),
                    cx,
                )
                .into_any_element()
            });
        }
        for _ in chunk.len()..per_row {
            row = row.child(div().flex_1());
        }
        rows = rows.child(row);
    }
    let chip = add_chip(app, Zone::Area(Area::Numbers(kind)), cx);
    rows.children(chip).into_any_element()
}

/// Shown where everything has been hidden, with the way back.
fn nothing_shown(app: &SpikeApp, text: &'static str, cx: &mut Context<SpikeApp>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .p_6()
        .text_color(rgb(DIM))
        .child(text)
        .children((!app.customizing()).then(|| {
            flat_action_button(
                "perf-customize",
                "Customize",
                true,
                cx.listener(|this, _, window, cx| this.start_customizing(window, cx)),
            )
        }))
        .into_any_element()
}

fn device_page(
    app: &SpikeApp,
    system: &SystemSnapshot,
    device: &Device,
    small: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let item = &device.item;
    let kind = device.reference.kind;
    let content = &app.layouts.active().content;
    let scope = Scope::Device(device.reference.id.clone());
    let size = content.graph_size(kind, &scope);
    let sections = content.visible_for(Area::Sections(kind), &scope);
    if sections.is_empty() && !app.customizing() {
        return nothing_shown(app, "Everything on this page is hidden.", cx);
    }
    let histories = &app.history;
    let mut page = div()
        .id("perf-detail")
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .track_scroll(&app.part_scrolls.device_page)
        .overflow_y_scroll()
        .px(px(if small { 16.0 } else { 24.0 }))
        .py(px(16.0))
        .gap_4();
    for section in sections {
        let body = match section.id {
            "heading" => heading(item),
            "main_graph" => {
                let (unit, floor) = unit_for_item(item);
                let series = histories.main_series(&item.key);
                let graph_key = format!("perf-main-graph-{}", item.key.pref_value());
                let timestamps = histories.timestamps_for(series.len(), app.refresh_ms);
                let hover = GraphHoverConfig {
                    graph_id: graph_id_hash(&graph_key),
                    element_id: SharedString::from(graph_key),
                    sync_group: None,
                    timestamps: &timestamps,
                    active_hover: app.graph_hover,
                };
                div()
                    .w_full()
                    .border_1()
                    .border_color(rgb(0x343434))
                    .child(interactive_line_graph(
                        &series,
                        item.accent,
                        graph_height(if small { 166.0 } else { 226.0 }, size),
                        true,
                        true,
                        unit,
                        floor,
                        hover,
                        cx,
                    ))
                    .into_any_element()
            }
            "cores" => core_graphs(
                app,
                system,
                histories,
                item,
                if small { 2 } else { 4 },
                graph_height(44.0, size),
                cx,
            ),
            "usage_bar" => memory_composition_bar(system),
            "extra_graphs" => {
                let mut row = div().flex().flex_row().gap_3().w_full();
                for spec in content.visible_for(Area::Graphs(kind), &scope) {
                    let height = graph_height(74.0, size);
                    if let Some(graph) =
                        small_graph(app, spec.id, spec.label, histories, item, height, cx)
                    {
                        row = row.child(block(app, spec, Flow::Row, graph, cx).flex_1());
                    }
                }
                row.children(add_chip(app, Zone::Area(Area::Graphs(kind)), cx))
                    .into_any_element()
            }
            "numbers" => {
                let parts = content.visible_for(Area::Numbers(kind), &scope);
                numbers(
                    app,
                    kind,
                    system,
                    item,
                    &parts,
                    if small { 2 } else { 3 },
                    cx,
                )
            }
            _ => continue,
        };
        page = page.child(
            block(app, section, Flow::Column, body, cx)
                .flex_shrink_0()
                .w_full(),
        );
    }
    let zone = Zone::Area(Area::Sections(kind));
    let page = with_zone_menu(page.children(add_chip(app, zone, cx)), zone, cx);
    let place = Some(&app.part_scrolls.device_page);
    scroll_bars("perf-detail-bar", page, place, None).into_any_element()
}

fn toolbar_part(app: &SpikeApp, id: &str, cx: &mut Context<SpikeApp>) -> AnyElement {
    let page = app.performance();
    let icon = part_icon(Area::PerformanceToolbar, id).unwrap_or_default();
    let button = |id, label, on| ToolButton {
        id,
        icon,
        label,
        enabled: true,
        look: ButtonLook::Toggle(on),
    };
    match id {
        "tab_view" => tool_button(
            app,
            button("perf-tab-view", "Tab view", !page.view_all),
            cx.listener(|this, _, _, cx| {
                this.change_performance(cx, |page| page.view_all = false);
            }),
        ),
        "view_all" => tool_button(
            app,
            button("perf-view-all", "View all", page.view_all),
            cx.listener(|this, _, _, cx| {
                this.change_performance(cx, |page| page.view_all = true);
            }),
        ),
        "all_adapters" => tool_button(
            app,
            button(
                "perf-show-all-adapters",
                "Show all adapters",
                page.show_all_adapters,
            ),
            cx.listener(|this, _, _, cx| this.toggle_all_adapters(cx)),
        ),
        "pause" => tool_button(
            app,
            ToolButton {
                icon: if app.paused { "\u{E768}" } else { icon },
                ..button(
                    "perf-pause",
                    if app.paused { "Resume" } else { "Pause" },
                    false,
                )
            },
            cx.listener(|this, _, _, cx| {
                this.paused = !this.paused;
                cx.notify();
            }),
        ),
        _ => div().into_any_element(),
    }
}

fn header(app: &SpikeApp, small: bool, cx: &mut Context<SpikeApp>) -> AnyElement {
    let area = Area::PerformanceToolbar;
    let title = page_title("Performance", title_switcher(app, cx));
    if app.customizing() {
        return editable_toolbar(app, area, title, cx);
    }
    let has_extra = app
        .snapshot
        .as_ref()
        .is_some_and(|snapshot| has_extra_adapters(&snapshot.system));
    let mut ids: Vec<&'static str> = app
        .layouts
        .active()
        .content
        .visible(area)
        .iter()
        .map(|part| part.id)
        .filter(|id| *id != "all_adapters" || has_extra)
        .collect();
    if app.paused && !ids.contains(&"pause") {
        // Nobody should be stuck with frozen graphs.
        ids.push("pause");
    }
    let mut controls = div().flex().flex_row().items_center().gap_2();
    for id in ids {
        let part = toolbar_part(app, id, cx);
        controls = controls.child(with_part_menu(app, area, id, div().child(part), cx));
    }
    let state = if app.paused {
        "Paused — history frozen"
    } else {
        "Live system activity · 60-sample history"
    };
    let bar = div()
        .id("perf-header")
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .h(px(60.0))
        .px(px(if small { 16.0 } else { 20.0 }))
        .flex_shrink_0()
        .bg(rgb(0x202020))
        .border_b_1()
        .border_color(rgb(0x2a2a2a))
        .child(
            div()
                .flex()
                .flex_col()
                .child(title)
                .child(div().text_xs().text_color(rgb(DIM)).child(state)),
        )
        .child(controls);
    with_zone_menu(bar, Zone::Area(area), cx).into_any_element()
}

fn tiles(
    app: &SpikeApp,
    devices: &[Device],
    small: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let mut grid = div()
        .id("perf-all-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .track_scroll(&app.part_scrolls.tiles)
        .overflow_y_scroll()
        .p_4()
        .gap_4();
    let per_row = if small { 1 } else { 2 };
    for (row_index, chunk) in devices.chunks(per_row).enumerate() {
        let mut row = div().flex().flex_row().w_full().gap_4().items_stretch();
        for (offset, device) in chunk.iter().enumerate() {
            let active = device.item.key == app.selected_resource;
            let tile = performance_tile(app, &device.item, &app.history, active, small, cx);
            let index = row_index * per_row + offset;
            row = row.child(
                device_entry(app, index, device, Flow::Row, tile, cx)
                    .flex_1()
                    .min_w(px(0.0)),
            );
        }
        for _ in chunk.len()..per_row {
            row = row.child(div().flex_1());
        }
        grid = grid.child(row);
    }
    let grid = grid.children(add_chip(app, Zone::Devices, cx));
    let grid = with_zone_menu(grid, Zone::Devices, cx);
    scroll_bars("perf-all-bar", grid, Some(&app.part_scrolls.tiles), None).into_any_element()
}

pub(crate) fn performance_view(
    app: &SpikeApp,
    small: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let header = header(app, small, cx);
    let page = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .bg(rgb(crate::BG))
        .child(header);
    let Some(system) = app.snapshot.as_ref().map(|snapshot| &snapshot.system) else {
        return page
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(DIM))
                    .child("Waiting for performance data…"),
            )
            .into_any_element();
    };
    let devices = app.shown_devices();
    let Some(open) = app.open_device() else {
        let chip = add_chip(app, Zone::Devices, cx);
        let page = page
            .child(nothing_shown(app, "No devices to show.", cx))
            .children(chip.map(|chip| chip.m_4()));
        return with_zone_menu(page, Zone::Devices, cx).into_any_element();
    };
    if app.performance().view_all {
        return page
            .child(tiles(app, &devices, small, cx))
            .into_any_element();
    }

    let side = list_side(app.performance().list_side, small);
    let stacked = matches!(side, ListSide::Left | ListSide::Right);
    let mut list = div()
        .id("perf-tab-scroll")
        .track_scroll(&app.part_scrolls.devices)
        .flex()
        .flex_shrink_0()
        .bg(rgb(0x181818))
        .border_color(rgb(0x2a2a2a));
    list = match side {
        ListSide::Right => list.border_l_1(),
        ListSide::Top => list.border_b_1(),
        ListSide::Bottom => list.border_t_1(),
        ListSide::Automatic | ListSide::Left => list.border_r_1(),
    };
    list = if stacked {
        list.flex_col()
            .w(px(if small { 190.0 } else { 226.0 }))
            .h_full()
            .overflow_y_scroll()
            .py_1()
    } else {
        list.flex_row()
            .w_full()
            .h(px(if app.customizing() { 62.0 } else { 54.0 }))
            .overflow_x_scroll()
    };
    for (index, device) in devices.iter().enumerate() {
        let item = &device.item;
        let active = item.key == open.item.key;
        list = list.child(if stacked {
            let series = app.history.main_series(&item.key);
            let row = perf_resource_row(item, active, &series, cx);
            device_entry(app, index, device, Flow::Column, row, cx).flex_shrink_0()
        } else {
            let pill = perf_tab_pill(item, active, cx);
            device_entry(app, index, device, Flow::Row, pill, cx)
                .flex()
                .flex_1()
                .min_w(px(if app.customizing() { 130.0 } else { 96.0 }))
                .h_full()
        });
    }
    let chip = add_chip(app, Zone::Devices, cx);
    let list = list.children(chip.map(|chip| {
        if stacked {
            chip.mx_2().my_1()
        } else {
            chip.mx_2().my_auto()
        }
    }));
    let list = with_zone_menu(list, Zone::Devices, cx);
    let place = Some(&app.part_scrolls.devices);
    let (down, sideways) = if stacked {
        (place, None)
    } else {
        (None, place)
    };
    let list = scroll_bars("perf-tab-bar", list, down, sideways);
    let detail = device_page(app, system, &open, small, cx);
    let body = div().flex().flex_1().min_w(px(0.0)).min_h(px(0.0));
    let body = match side {
        ListSide::Automatic | ListSide::Left => body.flex_row().child(list).child(detail),
        ListSide::Right => body.flex_row().child(detail).child(list),
        ListSide::Top => body.flex_col().child(list).child(detail),
        ListSide::Bottom => body.flex_col().child(detail).child(list),
    };
    page.child(body).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::{
        DevicesSnapshot, DiskDeviceSnapshot, GpuDeviceSnapshot, NetworkDeviceSnapshot, catalog,
    };

    fn empty_system() -> SystemSnapshot {
        SystemSnapshot {
            cpu_percent: 0.0,
            physical_total_bytes: 0,
            physical_used_bytes: 0,
            commit_used_bytes: 0,
            commit_limit_bytes: 0,
            process_count: 0,
            thread_count: 0,
            handle_count: 0,
            logical_processor_count: 0,
            disk_busy_percent: None,
            network_percent: None,
            gpu_percent: None,
            power_watts: None,
            devices: DevicesSnapshot::default(),
            services: Vec::new(),
            startup_apps: Vec::new(),
            users: Vec::new(),
            integration: Default::default(),
        }
    }

    fn system() -> SystemSnapshot {
        let mut system = empty_system();
        system.devices = DevicesSnapshot {
            disks: vec![DiskDeviceSnapshot::default()],
            networks: vec![NetworkDeviceSnapshot {
                key: "lan".to_string(),
                is_extra: true,
                ..Default::default()
            }],
            gpus: vec![GpuDeviceSnapshot::default()],
            ..Default::default()
        };
        system
    }

    #[test]
    fn devices_and_what_is_drawn_for_them_match() {
        let kinds: Vec<(DeviceKind, bool)> = devices(&system())
            .iter()
            .map(|device| {
                let same = matches!(
                    (&device.item.kind, device.reference.kind),
                    (ResourceKind::Cpu, DeviceKind::Cpu)
                        | (ResourceKind::Memory, DeviceKind::Ram)
                        | (ResourceKind::Disk(_), DeviceKind::Disk)
                        | (ResourceKind::Network(_), DeviceKind::Network)
                        | (ResourceKind::Gpu(_), DeviceKind::Gpu)
                );
                (device.reference.kind, same)
            })
            .collect();
        assert_eq!(kinds.len(), 5);
        assert!(kinds.iter().all(|(_, same)| *same));
        // The adapter is left out by default.
        let shown = arranged(&PerformanceSetup::default(), devices(&system()));
        assert_eq!(shown.len(), 4);
    }

    #[test]
    fn every_number_in_the_catalog_has_a_value() {
        let system = system();
        let histories = ResourceHistories::new();
        for device in devices(&system) {
            let kind = device.reference.kind;
            let labels: Vec<String> = resource_stats(&system, &histories, &device.item)
                .into_iter()
                .map(|(label, _)| label)
                .collect();
            let parts: Vec<&str> = catalog()
                .iter()
                .filter(|part| part.area == Area::Numbers(kind))
                .map(|part| part.label)
                .collect();
            assert_eq!(labels, parts, "{kind:?}");
        }
    }

    #[test]
    fn automatic_puts_the_list_where_it_was_before() {
        assert_eq!(list_side(ListSide::Automatic, false), ListSide::Left);
        assert_eq!(list_side(ListSide::Automatic, true), ListSide::Top);
        assert_eq!(list_side(ListSide::Right, true), ListSide::Right);
    }
}
