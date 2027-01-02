//! GPUI presentation layer for Oxet Task Manager.

mod app_logo;
mod colors;
mod command_center;
mod command_dialog;
mod command_store;
mod customize;
mod data_table;
mod details_page;
mod format;
mod graph_hover;
mod hidden_parts;
mod keyboard;
mod layout_store;
mod layout_switcher;
mod logo;
mod network_switch;
mod outside;
mod own_commands;
mod performance_page;
mod preview_pane;
mod priority;
mod process_groups;
mod process_menu;
mod process_parts;
mod process_table;
mod reveal;
mod scroll_bar;
mod search_box;
mod services_page;
mod settings_finder;
mod settings_store;
mod setup_file;
mod share;
mod shared_file;
mod shortcuts;
mod skill;
mod startup_page;
mod tab_bar;
mod text_field;
mod theme;
mod toolbar;
mod updates;
mod users_page;
mod watch;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::mem::size_of;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use app_logo::AppLogo;
use colors::{ColorEdit, color_settings};
use command_center::{CommandCenter, command_center};
use command_dialog::{CommandDraft, command_dialog};
use command_store::CommandStore;
use customize::{
    CommandGate, CustomizeState, GateError, PartMenu, QuickUndo, Spots, Zone, customize_bar,
    customize_popups, header_add_chip,
};
use data_table::{table_scroll, table_width};
use details_page::{DetailsRow, details_rows_grouped, details_section_id, details_view};
use flume::{Receiver, Sender};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Axis, Bounds, ClipboardItem, Context,
    FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, PathBuilder, Pixels, QuitMode, Render, RenderImage,
    ScrollHandle, ScrollStrategy, StatefulInteractiveElement, Styled, Subscription, Task, TaskExt,
    TitlebarOptions, UniformList, UniformListScrollHandle, Window, WindowAppearance, WindowBounds,
    WindowOptions, canvas, div, point, px, size, uniform_list,
};
use gpui_platform::application;
use graph_hover::{GraphHover, local_seconds_of_day};
use hidden_parts::hidden_parts_settings;
use keyboard::{KeyEdit, keyboard_settings};
use layout_store::{
    LayoutStore, LegacyTable, Loaded, SharedSettings, SwitcherPosition, write_safely,
};
use layout_switcher::{
    SwitcherMenu, layouts_settings, page_title, render_switcher_menu, reset_dialog, switcher_tabs,
    title_switcher,
};
use network_switch::{network_settings, network_wanted, wanted_data};
use outside::{Backup, Kept, OutsideChanges, OutsideNotice, outside_settings, restore_dialog};
use own_commands::{
    ReadyCommand, command_labels_width, commands_settings, delete_dialog, run_dialog,
};
use performance_page::{DeviceMenu, device_menu, performance_view};
use preview_pane::{
    DEFAULT_PREVIEW_WIDTH, PREVIEW_SPLITTER_WIDTH, PreviewResizeDrag, clamp_preview_width,
    preview_pane, preview_splitter,
};
use priority::{PriorityChange, PriorityMenu, priority_dialog, priority_menu, priority_settings};
use process_groups::{GroupMenu, group_menu, render_heading};
use process_menu::{Submenu, process_menu};
use process_parts::{render_toolbar, shown_tab, view_after_layout_change};
use process_table::{
    CellContext, ResizeDrag, column_widths, lead_column, render_cell, render_header,
};
use reveal::{PartScrolls, RevealRequest};
use scroll_bar::{ScrollBarMode, scroll_area, scroll_bars, set_scroll_bar_mode};
use search_box::{SearchField, search_keeps_focus};
use serde::{Deserialize, Serialize};
use services_page::services_view;
use settings_finder::{FOUND_BG, FoundSetting, found_marker, set_found_setting};
use settings_store::{Chosen, SettingsStore};
use setup_file::ImportUndo;
use share::{ShareDialog, share_view};
#[cfg(windows)]
pub use shortcuts::create_desktop_shortcut;
use startup_page::startup_view;
use tab_bar::{BarShape, bar_menu, render_tab_bar};
use text_field::{FieldKey, TextField};
use theme::{ACCENT_LINE, MENU_LIT, ON_ACCENT, rgb, rgba, set_colors, set_light_theme};
use tm_core::{
    ActionResult, AppCommand, Approval, Area, ColorEntries, Colors, DEFAULT_HISTORY_MINUTES,
    DataNeeds, DiskDeviceSnapshot, EndPrompt, GpuDeviceSnapshot, GroupBy, KeyAction, Layout,
    LayoutSet, NetworkAccess, NetworkDeviceSnapshot, Page, ProcessHistory, ProcessKey,
    ProcessSnapshot, ProcessTarget, SavedSort, ServiceAction, ServiceSnapshot, Shortcuts, Side,
    Snapshot, StartupAppSnapshot, StartupTarget, SystemSnapshot, TabBar, TaskManagerIntegration,
    UserSessionAction, UserSessionSnapshot, end_task_prompt, format_bytes, format_disk_rate,
    format_gpu_percent, format_network_rate, format_percent, format_percent_header, own_command_id,
    parent_of, process_tree, sanitize_history_minutes,
};
use toolbar::icons_only;
use updates::{UpdateMode, UpdateState, channel_from_pref, update_message, update_settings};
use users_page::{UserRow, UserSelection, users_view};

/// Developer builds have a name of their own, so they run next to an installed
/// Oxet and never move its window.
pub const WINDOW_TITLE: &str = if cfg!(debug_assertions) {
    "Oxet Task Manager (developer build)"
} else {
    "Oxet Task Manager"
};

trait RestrictUniformListScroll {
    fn restrict_scroll_to_axis(self) -> Self;
}

impl RestrictUniformListScroll for UniformList {
    fn restrict_scroll_to_axis(mut self) -> Self {
        self.style().restrict_scroll_to_axis = Some(true);
        self
    }
}

const RUN_DIALOG_W: f32 = 470.0;
const RUN_DIALOG_H: f32 = 238.0;
const DETAILS_DIALOG_W: f32 = 620.0;
const DETAILS_DIALOG_H: f32 = 552.0;
const NOTICE_DURATION: Duration = Duration::from_secs(4);
const HISTORY_LEN: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Processes,
    Performance,
    Details,
    Services,
    StartupApps,
    Users,
    Settings,
}

impl View {
    /// The customizable page on screen. Settings cannot be customized.
    fn page(self) -> Option<Page> {
        match self {
            View::Processes => Some(Page::Processes),
            View::Performance => Some(Page::Performance),
            View::Details => Some(Page::Details),
            View::Services => Some(Page::Services),
            View::StartupApps => Some(Page::StartupApps),
            View::Users => Some(Page::Users),
            View::Settings => None,
        }
    }

    fn pref_value(self) -> usize {
        match self {
            View::Processes => 0,
            View::Performance => 1,
            View::Details => 2,
            View::Services => 3,
            View::Settings => 4,
            View::StartupApps => 5,
            View::Users => 6,
        }
    }

    fn from_pref(value: usize) -> Option<Self> {
        match value {
            0 => Some(View::Processes),
            1 => Some(View::Performance),
            2 => Some(View::Details),
            3 => Some(View::Services),
            4 => Some(View::Settings),
            5 => Some(View::StartupApps),
            6 => Some(View::Users),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeMode {
    Dark,
    Light,
    System,
}

impl ThemeMode {
    fn from_pref(value: &str) -> Self {
        match value {
            "light" => ThemeMode::Light,
            "system" => ThemeMode::System,
            _ => ThemeMode::Dark,
        }
    }

    fn pref_value(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
            ThemeMode::System => "system",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DetailsColumn {
    Name,
    Pid,
    Status,
    User,
    Cpu,
    Memory,
    Commit,
    PagedPool,
    NonpagedPool,
    Priority,
    CpuTime,
    Threads,
    Handles,
    Platform,
    Architecture,
    StartTime,
    Path,
    CommandLine,
}

impl DetailsColumn {
    const ALL: [DetailsColumn; 18] = [
        DetailsColumn::Name,
        DetailsColumn::Pid,
        DetailsColumn::Status,
        DetailsColumn::User,
        DetailsColumn::Cpu,
        DetailsColumn::Memory,
        DetailsColumn::Commit,
        DetailsColumn::PagedPool,
        DetailsColumn::NonpagedPool,
        DetailsColumn::Priority,
        DetailsColumn::CpuTime,
        DetailsColumn::Threads,
        DetailsColumn::Handles,
        DetailsColumn::Platform,
        DetailsColumn::Architecture,
        DetailsColumn::StartTime,
        DetailsColumn::Path,
        DetailsColumn::CommandLine,
    ];

    #[cfg(test)]
    fn index(self) -> usize {
        self as usize
    }

    fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// ID in the parts catalog.
    fn part_id(self) -> &'static str {
        match self {
            DetailsColumn::Name => "name",
            DetailsColumn::Pid => "pid",
            DetailsColumn::Status => "status",
            DetailsColumn::User => "user",
            DetailsColumn::Cpu => "cpu",
            DetailsColumn::Memory => "ram",
            DetailsColumn::Commit => "commit",
            DetailsColumn::PagedPool => "paged_pool",
            DetailsColumn::NonpagedPool => "nonpaged_pool",
            DetailsColumn::Priority => "priority",
            DetailsColumn::CpuTime => "cpu_time",
            DetailsColumn::Threads => "threads",
            DetailsColumn::Handles => "handles",
            DetailsColumn::Platform => "platform",
            DetailsColumn::Architecture => "architecture",
            DetailsColumn::StartTime => "start_time",
            DetailsColumn::Path => "path",
            DetailsColumn::CommandLine => "command_line",
        }
    }

    fn from_part_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|column| column.part_id() == id)
    }

    fn width(self) -> f32 {
        match self {
            DetailsColumn::Name => 190.0,
            DetailsColumn::Pid => 68.0,
            DetailsColumn::Status => 88.0,
            DetailsColumn::User => 190.0,
            DetailsColumn::Cpu => 68.0,
            DetailsColumn::Memory => 92.0,
            DetailsColumn::Commit => 92.0,
            DetailsColumn::PagedPool => 82.0,
            DetailsColumn::NonpagedPool => 82.0,
            DetailsColumn::Priority => 96.0,
            DetailsColumn::CpuTime => 92.0,
            DetailsColumn::Threads => 68.0,
            DetailsColumn::Handles => 68.0,
            DetailsColumn::Platform => 72.0,
            DetailsColumn::Architecture => 88.0,
            DetailsColumn::StartTime => 140.0,
            DetailsColumn::Path => 280.0,
            DetailsColumn::CommandLine => 360.0,
        }
    }

    fn is_numeric(self) -> bool {
        matches!(
            self,
            DetailsColumn::Pid
                | DetailsColumn::Cpu
                | DetailsColumn::Memory
                | DetailsColumn::Commit
                | DetailsColumn::PagedPool
                | DetailsColumn::NonpagedPool
                | DetailsColumn::CpuTime
                | DetailsColumn::Threads
                | DetailsColumn::Handles
        )
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum ResourceKey {
    Cpu,
    Memory,
    Disk(u32),
    Network(String),
    Gpu(String),
}

impl ResourceKey {
    fn pref_value(&self) -> String {
        match self {
            ResourceKey::Cpu => "cpu".to_string(),
            ResourceKey::Memory => "memory".to_string(),
            ResourceKey::Disk(index) => format!("disk:{index}"),
            ResourceKey::Network(key) => format!("net:{key}"),
            ResourceKey::Gpu(key) => format!("gpu:{key}"),
        }
    }

    fn from_pref(value: &str) -> Self {
        if value == "memory" {
            ResourceKey::Memory
        } else if let Some(rest) = value.strip_prefix("disk:") {
            rest.parse::<u32>()
                .map(ResourceKey::Disk)
                .unwrap_or(ResourceKey::Cpu)
        } else if let Some(rest) = value.strip_prefix("net:") {
            ResourceKey::Network(rest.to_string())
        } else if let Some(rest) = value.strip_prefix("gpu:") {
            ResourceKey::Gpu(rest.to_string())
        } else {
            ResourceKey::Cpu
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GraphUnit {
    Percent,
    Bytes,
    BytesPerSecond,
    BitsPerSecond,
}

#[derive(Clone)]
struct DiskHistory {
    active: VecDeque<f64>,
    read: VecDeque<f64>,
    write: VecDeque<f64>,
}

impl Default for DiskHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl DiskHistory {
    fn new() -> Self {
        Self {
            active: zero_series(),
            read: zero_series(),
            write: zero_series(),
        }
    }
}

#[derive(Clone)]
struct NetworkHistory {
    send: VecDeque<f64>,
    receive: VecDeque<f64>,
}

impl Default for NetworkHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkHistory {
    fn new() -> Self {
        Self {
            send: zero_series(),
            receive: zero_series(),
        }
    }

    fn total(&self) -> Vec<f64> {
        self.send
            .iter()
            .zip(self.receive.iter())
            .map(|(send, receive)| send + receive)
            .collect()
    }
}

#[derive(Clone)]
struct GpuHistory {
    utilization: VecDeque<f64>,
    dedicated: VecDeque<f64>,
    shared: VecDeque<f64>,
}

impl Default for GpuHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuHistory {
    fn new() -> Self {
        Self {
            utilization: zero_series(),
            dedicated: zero_series(),
            shared: zero_series(),
        }
    }
}

fn zero_series() -> VecDeque<f64> {
    VecDeque::from(vec![0.0; HISTORY_LEN])
}

#[derive(Clone)]
struct ResourceHistories {
    cpu: VecDeque<f64>,
    cpu_cores: Vec<VecDeque<f64>>,
    memory: VecDeque<f64>,
    disks: HashMap<u32, DiskHistory>,
    networks: HashMap<String, NetworkHistory>,
    gpus: HashMap<String, GpuHistory>,
    /// Local clock time (seconds since midnight) for each recorded sample.
    timestamps: VecDeque<u32>,
}

impl ResourceHistories {
    fn new() -> Self {
        let now = local_seconds_of_day();
        let mut timestamps = VecDeque::with_capacity(HISTORY_LEN);
        for step in (0..HISTORY_LEN as u32).rev() {
            timestamps.push_back((now + 86_400 - (step % 86_400)) % 86_400);
        }
        Self {
            cpu: zero_series(),
            cpu_cores: Vec::new(),
            memory: zero_series(),
            disks: HashMap::new(),
            networks: HashMap::new(),
            gpus: HashMap::new(),
            timestamps,
        }
    }

    fn push(series: &mut VecDeque<f64>, value: f64) {
        if series.len() >= HISTORY_LEN {
            series.pop_front();
        }
        series.push_back(value);
    }

    fn timestamps_for(&self, len: usize, refresh_ms: u64) -> Vec<u32> {
        if len == 0 {
            return Vec::new();
        }
        let step = (refresh_ms / 1000).max(1) as u32;
        if self.timestamps.len() >= len {
            return self
                .timestamps
                .iter()
                .skip(self.timestamps.len() - len)
                .copied()
                .collect();
        }
        let latest = self
            .timestamps
            .back()
            .copied()
            .unwrap_or_else(local_seconds_of_day);
        (0..len as u32)
            .rev()
            .map(|offset| (latest + 86_400 - ((offset * step) % 86_400)) % 86_400)
            .collect()
    }

    fn record(&mut self, system: &SystemSnapshot, collected: DataNeeds, clock_secs: u32) {
        if self.timestamps.len() >= HISTORY_LEN {
            self.timestamps.pop_front();
        }
        self.timestamps.push_back(clock_secs % 86_400);
        Self::push(&mut self.cpu, system.cpu_percent as f64);
        Self::push(&mut self.memory, system.memory_used_percent() as f64);
        let devices = &system.devices;
        let cores = &devices.cpu.per_core_percent;
        if !cores.is_empty() {
            while self.cpu_cores.len() < cores.len() {
                self.cpu_cores.push(zero_series());
            }
            self.cpu_cores.truncate(cores.len());
            for (index, value) in cores.iter().enumerate() {
                Self::push(&mut self.cpu_cores[index], *value as f64);
            }
        }
        for disk in &devices.disks {
            let history = self.disks.entry(disk.index).or_default();
            Self::push(
                &mut history.active,
                disk.active_percent.unwrap_or(0.0) as f64,
            );
            Self::push(&mut history.read, disk.read_bytes_per_sec.unwrap_or(0.0));
            Self::push(&mut history.write, disk.write_bytes_per_sec.unwrap_or(0.0));
        }
        for network in &devices.networks {
            let history = self.networks.entry(network.key.clone()).or_default();
            Self::push(&mut history.send, network.send_bytes_per_sec.unwrap_or(0.0));
            Self::push(
                &mut history.receive,
                network.receive_bytes_per_sec.unwrap_or(0.0),
            );
        }
        if !collected.contains(DataNeeds::GPU) {
            // Start over once it is collected again, instead of showing zeros
            // that were never measured.
            self.gpus.clear();
            return;
        }
        for gpu in &devices.gpus {
            let history = self.gpus.entry(gpu.key.clone()).or_default();
            Self::push(
                &mut history.utilization,
                gpu.utilization_percent.unwrap_or(0.0) as f64,
            );
            Self::push(
                &mut history.dedicated,
                gpu.dedicated_memory_used_bytes.unwrap_or(0) as f64,
            );
            Self::push(
                &mut history.shared,
                gpu.shared_memory_used_bytes.unwrap_or(0) as f64,
            );
        }
    }

    fn main_series(&self, key: &ResourceKey) -> Vec<f64> {
        match key {
            ResourceKey::Cpu => self.cpu.iter().copied().collect(),
            ResourceKey::Memory => self.memory.iter().copied().collect(),
            ResourceKey::Disk(index) => self
                .disks
                .get(index)
                .map(|history| history.active.iter().copied().collect())
                .unwrap_or_else(|| zero_series().into_iter().collect()),
            ResourceKey::Network(key) => self
                .networks
                .get(key)
                .map(NetworkHistory::total)
                .unwrap_or_else(|| zero_series().into_iter().collect()),
            ResourceKey::Gpu(key) => self
                .gpus
                .get(key)
                .map(|history| history.utilization.iter().copied().collect())
                .unwrap_or_else(|| zero_series().into_iter().collect()),
        }
    }
}

#[derive(Clone)]
enum ResourceKind {
    Cpu,
    Memory,
    Disk(DiskDeviceSnapshot),
    Network(NetworkDeviceSnapshot),
    Gpu(GpuDeviceSnapshot),
}

#[derive(Clone)]
struct ResourceItem {
    key: ResourceKey,
    kind: ResourceKind,
    title: String,
    detail: String,
    current: String,
    big_value: String,
    subtitle: String,
    accent: u32,
}

const CPU_COLOR: u32 = 0x4c9be8;
const MEMORY_COLOR: u32 = 0x9b7bff;
const DISK_COLOR: u32 = 0x3fc7a4;
const NETWORK_COLOR: u32 = 0xf0b24a;
const GPU_COLOR: u32 = 0xe06c9f;

fn format_rate_short(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return "0 Kbps".to_string();
    }
    let bits = bytes_per_sec * 8.0;
    if bits >= 1_000_000_000.0 {
        format!("{:.1} Gbps", bits / 1_000_000_000.0)
    } else if bits >= 1_000_000.0 {
        format!("{:.1} Mbps", bits / 1_000_000.0)
    } else {
        format!("{:.1} Kbps", bits / 1_000.0)
    }
}

fn format_network_pair(send_bytes: f64, receive_bytes: f64) -> String {
    let send = send_bytes.max(0.0) * 8.0;
    let receive = receive_bytes.max(0.0) * 8.0;
    let peak = send.max(receive);
    if peak <= 0.0 {
        "S: 0  R: 0 Kbps".to_string()
    } else if peak >= 1_000_000_000.0 {
        format!("S: {:.1}  R: {:.1} Gbps", send / 1e9, receive / 1e9)
    } else if peak >= 1_000_000.0 {
        format!("S: {:.1}  R: {:.1} Mbps", send / 1e6, receive / 1e6)
    } else {
        format!("S: {:.1}  R: {:.1} Kbps", send / 1e3, receive / 1e3)
    }
}

fn format_bytes_per_sec(value: f64) -> String {
    if !value.is_finite() || value <= 0.0 {
        return "0 B/s".to_string();
    }
    if value >= 1_000_000_000.0 {
        format!("{:.1} GB/s", value / 1_000_000_000.0)
    } else if value >= 1_000_000.0 {
        format!("{:.1} MB/s", value / 1_000_000.0)
    } else if value >= 1_000.0 {
        format!("{:.1} KB/s", value / 1_000.0)
    } else {
        format!("{value:.0} B/s")
    }
}

fn format_link_speed(bits_per_sec: u64) -> String {
    if bits_per_sec >= 1_000_000_000 {
        format!("{:.0} Gbps", bits_per_sec as f64 / 1_000_000_000.0)
    } else if bits_per_sec >= 1_000_000 {
        format!("{:.0} Mbps", bits_per_sec as f64 / 1_000_000.0)
    } else if bits_per_sec >= 1_000 {
        format!("{:.0} Kbps", bits_per_sec as f64 / 1_000.0)
    } else {
        format!("{bits_per_sec} bps")
    }
}

fn format_uptime(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let secs = seconds % 60;
    format!("{days}:{hours:02}:{minutes:02}:{secs:02}")
}

fn format_speed_ghz(mhz: u32) -> String {
    format!("{:.2} GHz", mhz as f32 / 1000.0)
}

/// Every device in its default order, which `device_refs` shares.
fn build_resource_items(system: &SystemSnapshot) -> Vec<ResourceItem> {
    let devices = &system.devices;
    let mut items = Vec::new();

    let speed = devices
        .cpu
        .current_speed_mhz
        .filter(|value| *value > 0)
        .or_else(|| (devices.cpu.base_speed_mhz > 0).then_some(devices.cpu.base_speed_mhz));
    let cpu_current = match speed {
        Some(mhz) => format!(
            "{}%  {}",
            format_percent(system.cpu_percent),
            format_speed_ghz(mhz)
        ),
        None => format!("{}%", format_percent(system.cpu_percent)),
    };
    items.push(ResourceItem {
        key: ResourceKey::Cpu,
        kind: ResourceKind::Cpu,
        title: "CPU".to_string(),
        detail: String::new(),
        current: cpu_current,
        big_value: format!("{}%", format_percent(system.cpu_percent)),
        subtitle: devices.cpu.name.clone(),
        accent: CPU_COLOR,
    });

    let memory_percent = system.memory_used_percent();
    items.push(ResourceItem {
        key: ResourceKey::Memory,
        kind: ResourceKind::Memory,
        title: "RAM".to_string(),
        detail: String::new(),
        current: format!(
            "{:.1}/{:.1} GB ({}%)",
            system.physical_used_bytes as f64 / 1_073_741_824.0,
            system.physical_total_bytes.max(1) as f64 / 1_073_741_824.0,
            format_percent(memory_percent)
        ),
        big_value: format!("{}%", format_percent(memory_percent)),
        subtitle: format!(
            "{} of {} in use",
            format_bytes(system.physical_used_bytes),
            format_bytes(system.physical_total_bytes)
        ),
        accent: MEMORY_COLOR,
    });

    for disk in &devices.disks {
        let letters = if disk.drive_letters.is_empty() {
            "—".to_string()
        } else {
            disk.drive_letters.join(" ")
        };
        let detail = if disk.media_type.is_empty() && disk.bus_type.is_empty() {
            "Disk".to_string()
        } else if disk.bus_type.is_empty() {
            disk.media_type.clone()
        } else {
            format!("{} ({})", disk.media_type, disk.bus_type)
        };
        let active = format_percent_header(disk.active_percent);
        items.push(ResourceItem {
            key: ResourceKey::Disk(disk.index),
            kind: ResourceKind::Disk(disk.clone()),
            title: format!("Disk {} ({letters})", disk.index),
            detail,
            current: active.clone(),
            big_value: active,
            subtitle: if disk.model.is_empty() {
                format!("Disk {}", disk.index)
            } else {
                disk.model.clone()
            },
            accent: DISK_COLOR,
        });
    }

    for network in &devices.networks {
        let send = network.send_bytes_per_sec.unwrap_or(0.0);
        let receive = network.receive_bytes_per_sec.unwrap_or(0.0);
        let current = if !network.is_up {
            "Disconnected".to_string()
        } else {
            format_network_pair(send, receive)
        };
        items.push(ResourceItem {
            key: ResourceKey::Network(network.key.clone()),
            kind: ResourceKind::Network(network.clone()),
            title: network.title.clone(),
            detail: if network.description.is_empty() {
                network.name.clone()
            } else {
                network.description.clone()
            },
            current,
            big_value: format_rate_short(send + receive),
            subtitle: format!(
                "{} · {}",
                if network.description.is_empty() {
                    network.name.as_str()
                } else {
                    network.description.as_str()
                },
                network.status
            ),
            accent: NETWORK_COLOR,
        });
    }

    for gpu in &devices.gpus {
        let utilization = format_percent_header(gpu.utilization_percent);
        items.push(ResourceItem {
            key: ResourceKey::Gpu(gpu.key.clone()),
            kind: ResourceKind::Gpu(gpu.clone()),
            title: format!("GPU {}", gpu.index),
            detail: gpu.name.clone(),
            current: utilization.clone(),
            big_value: utilization,
            subtitle: gpu.name.clone(),
            accent: GPU_COLOR,
        });
    }
    items
}

fn has_extra_adapters(system: &SystemSnapshot) -> bool {
    system
        .devices
        .networks
        .iter()
        .any(|network| network.is_extra)
}
const BG: u32 = 0x1c1c1c;
const TABLE_BG: u32 = 0x1a1a1a;
const HEADER_BG: u32 = 0x242424;
const TEXT: u32 = 0xf0f0f0;
const MUTED: u32 = 0xb8b8b8;
const DIM: u32 = 0x8e8e8e;
const GREEN: u32 = 0x8fd87b;
const SELECTED_BG: u32 = 0x33383c;
const HEAT_BASE: u32 = 0x1f2e40;
const HEAT_TOP: u32 = 0x2d6db5;

#[derive(Clone)]
struct FlatProcess {
    process: ProcessSnapshot,
    group_root: ProcessKey,
    group_size: usize,
    is_root: bool,
    /// Rows above this one that it belongs to.
    depth: usize,
    parent: Option<ProcessKey>,
    has_children: bool,
    expanded: bool,
    targets: Vec<ProcessTarget>,
    icon: Option<Arc<RenderImage>>,
}

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
enum RowKind {
    Section {
        id: String,
        title: String,
        open: bool,
    },
    Process(FlatProcess),
}

#[derive(Clone)]
struct FlatRow {
    kind: RowKind,
}

impl FlatRow {
    fn process_key(&self) -> Option<ProcessKey> {
        match &self.kind {
            RowKind::Section { .. } => None,
            RowKind::Process(p) => Some(p.process.key),
        }
    }

    fn is(&self, key: ProcessKey) -> bool {
        self.process_key() == Some(key)
    }

    /// ID of a heading.
    fn heading(&self) -> Option<&str> {
        match &self.kind {
            RowKind::Section { id, .. } => Some(id),
            RowKind::Process(_) => None,
        }
    }

    fn process(&self) -> Option<&FlatProcess> {
        match &self.kind {
            RowKind::Section { .. } => None,
            RowKind::Process(p) => Some(p),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedWindow {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default)]
    maximized: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct UiPrefs {
    #[serde(default)]
    window: Option<SavedWindow>,
    #[serde(default = "default_sort_column")]
    sort_column: usize,
    #[serde(default = "default_true")]
    sort_descending: bool,
    #[serde(default = "default_widths")]
    widths: [f32; 8],
    #[serde(default = "default_true")]
    name_auto_grow: bool,
    #[serde(default)]
    view: usize,
    #[serde(default = "default_perf_resource")]
    perf_resource: String,
    #[serde(default)]
    perf_view_all: bool,
    #[serde(default)]
    show_all_adapters: bool,
    #[serde(default = "default_theme")]
    theme: String,
    #[serde(default = "default_scroll_bars")]
    scroll_bars: String,
    #[serde(default = "default_true")]
    confirm_end_task: bool,
    #[serde(default = "default_true")]
    restore_last_page: bool,
    #[serde(default = "default_refresh_ms")]
    refresh_ms: u64,
    #[serde(default = "default_history_minutes")]
    history_minutes: u32,
    /// Network use per app, once someone switched it on or off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    network_use: Option<bool>,
    /// Not in `settings.json`: only the person decides when Oxet uses the
    /// internet.
    #[serde(default = "default_updates")]
    updates: String,
    /// `stable`, `beta`, or empty (follows the running version).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    update_channel: String,
    /// When GitHub was last asked for a new version, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    update_checked: Option<u64>,
    /// The version someone does not want to hear about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    update_skipped: Option<String>,
    /// Show changes others make to Oxet's files.
    #[serde(default)]
    load_outside: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backup: Option<Backup>,
    #[serde(default)]
    details_sort_column: usize,
    #[serde(default)]
    details_sort_descending: bool,
    #[serde(default = "default_active_layout")]
    active_layout: String,
    /// Layout IDs in switcher order.
    #[serde(default)]
    layout_order: Vec<String>,
    #[serde(default = "default_switcher")]
    switcher: String,
    /// Closed headings in Processes, by layout. Not in the layout itself,
    /// which people share: a heading can be a publisher on this PC.
    #[serde(default)]
    closed_headings: BTreeMap<String, BTreeSet<String>>,
    /// Closed headings in Details (`"processes"`, `"system"`).
    #[serde(default)]
    details_closed_headings: BTreeSet<String>,
    /// Whether the Processes preview side pane is open.
    #[serde(default = "default_true")]
    preview_open: bool,
    /// Saved width of the Processes preview side pane.
    #[serde(default = "default_preview_width")]
    preview_width: f32,
    /// Chosen colors, also in `settings.json`.
    #[serde(default)]
    colors: ColorEntries,
    /// Changed keyboard shortcuts, also in `settings.json`.
    #[serde(default)]
    shortcuts: BTreeMap<String, String>,
}

fn default_active_layout() -> String {
    "full".to_string()
}

fn default_switcher() -> String {
    SwitcherPosition::default().pref_value().to_string()
}

fn default_scroll_bars() -> String {
    ScrollBarMode::default().pref_value().to_string()
}

fn default_updates() -> String {
    UpdateMode::default().pref_value().to_string()
}

fn default_theme() -> String {
    "dark".to_string()
}

fn default_refresh_ms() -> u64 {
    1000
}

fn default_history_minutes() -> u32 {
    DEFAULT_HISTORY_MINUTES
}

fn default_preview_width() -> f32 {
    DEFAULT_PREVIEW_WIDTH
}

fn default_perf_resource() -> String {
    "cpu".to_string()
}

fn default_sort_column() -> usize {
    LegacyTable::default().sort_column
}

fn default_widths() -> [f32; 8] {
    LegacyTable::default().widths
}

fn default_true() -> bool {
    true
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            window: None,
            sort_column: default_sort_column(),
            sort_descending: true,
            widths: default_widths(),
            name_auto_grow: true,
            view: 0,
            perf_resource: default_perf_resource(),
            perf_view_all: false,
            show_all_adapters: false,
            theme: default_theme(),
            scroll_bars: default_scroll_bars(),
            confirm_end_task: true,
            restore_last_page: true,
            refresh_ms: default_refresh_ms(),
            history_minutes: default_history_minutes(),
            network_use: None,
            updates: default_updates(),
            update_channel: String::new(),
            update_checked: None,
            update_skipped: None,
            load_outside: false,
            backup: None,
            details_sort_column: 0,
            details_sort_descending: false,
            active_layout: default_active_layout(),
            layout_order: Vec::new(),
            switcher: default_switcher(),
            closed_headings: BTreeMap::new(),
            details_closed_headings: BTreeSet::new(),
            preview_open: true,
            preview_width: default_preview_width(),
            colors: ColorEntries::new(),
            shortcuts: BTreeMap::new(),
        }
    }
}

impl UiPrefs {
    fn path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("Oxet").join("Task Manager").join("ui-state.json")
    }

    fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .map(Self::sanitized)
            .unwrap_or_default()
    }

    fn sanitized(mut self) -> Self {
        if View::from_pref(self.view).is_none() {
            self.view = 0;
        }
        if self.perf_resource.is_empty() {
            self.perf_resource = default_perf_resource();
        }
        if !matches!(self.theme.as_str(), "dark" | "light" | "system") {
            self.theme = default_theme();
        }
        if !matches!(self.refresh_ms, 1000 | 2000 | 5000) {
            self.refresh_ms = default_refresh_ms();
        }
        self.history_minutes = sanitize_history_minutes(self.history_minutes);
        self.preview_width = clamp_preview_width(self.preview_width);
        if self.details_sort_column >= DetailsColumn::ALL.len() {
            self.details_sort_column = 0;
        }
        if let Some(window) = &mut self.window {
            if !window.x.is_finite()
                || !window.y.is_finite()
                || !window.width.is_finite()
                || !window.height.is_finite()
            {
                self.window = None;
            } else {
                window.width = window.width.clamp(840.0, 3840.0);
                window.height = window.height.clamp(580.0, 2160.0);
            }
        }
        self
    }

    fn save(&self) -> std::io::Result<()> {
        self.save_to(&Self::path())
    }

    fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_safely(path, &serde_json::to_string_pretty(self)?)
    }

    /// Settings that moved into each layout in v0.3.
    fn shared_settings(&self) -> SharedSettings {
        let column = DetailsColumn::from_index(self.details_sort_column);
        SharedSettings {
            details_sort: SavedSort {
                column: column.unwrap_or(DetailsColumn::Name).part_id().to_string(),
                descending: self.details_sort_descending,
            },
            view_all: self.perf_view_all,
            show_all_adapters: self.show_all_adapters,
        }
    }

    fn legacy_table(&self) -> LegacyTable {
        LegacyTable {
            widths: self.widths,
            name_auto_grow: self.name_auto_grow,
            sort_column: self.sort_column,
            sort_descending: self.sort_descending,
        }
    }
}

/// Which table a process menu was opened from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuSource {
    Processes,
    Details,
}

#[derive(Clone)]
struct MenuState {
    source: MenuSource,
    x: Pixels,
    y: Pixels,
    group_root: ProcessKey,
    has_children: bool,
    expanded: bool,
    targets: Vec<ProcessTarget>,
    tree_targets: Vec<ProcessTarget>,
    process: ProcessSnapshot,
    /// What started it is still running.
    has_parent: bool,
    efficiency_enabled: bool,
    /// The item the arrow keys are on.
    row: Option<&'static str>,
    submenu: Option<Submenu>,
}

#[derive(Clone)]
enum ModalState {
    None,
    /// Ctrl+K.
    Center(Box<CommandCenter>),
    EndTask {
        prompt: EndPrompt,
        targets: Vec<ProcessTarget>,
    },
    RunTask {
        admin: bool,
    },
    Details {
        process: Box<ProcessSnapshot>,
    },
    ConfirmService {
        name: String,
        display_name: String,
        action: ServiceAction,
    },
    ConfirmUserSession {
        session_id: u32,
        user_name: String,
        is_current: bool,
        action: UserSessionAction,
    },
    NetworkActivation,
    ToggleTaskManager {
        enable: bool,
    },
    ConfirmReset {
        all: bool,
    },
    /// Picking what to export or import.
    Share(Box<ShareDialog>),
    /// Adding or changing one of the person's own commands.
    Command(Box<CommandDraft>),
    /// One of them is about to run.
    RunOwn(Box<ReadyCommand>),
    DeleteCommand {
        id: String,
        name: String,
    },
    /// Layouts from before an AI tool changed them.
    RestoreLayouts(Vec<Layout>),
    /// A priority that needs a warning or the priority helper.
    Priority(PriorityChange),
}

struct SpikeApp {
    snapshot: Option<Snapshot>,
    processes: Vec<ProcessSnapshot>,
    rows: Vec<FlatRow>,
    /// Groups that are open.
    expanded: HashSet<ProcessKey>,
    /// Processes in the tree with what they started hidden.
    closed_branches: HashSet<ProcessKey>,
    selected: Option<ProcessKey>,
    /// A heading instead of a process.
    selected_heading: Option<String>,
    group_menu: Option<GroupMenu>,
    priority_menu: Option<PriorityMenu>,
    commands: CommandGate,
    menu: Option<MenuState>,
    /// The item of the menu that the pointer rests on, until that opens or
    /// closes choices beside it.
    menu_wait: Option<(&'static str, Task<()>)>,
    modal: ModalState,
    view: View,
    selected_resource: ResourceKey,
    /// Right-click menu of a device on the Performance page.
    device_menu: Option<DeviceMenu>,
    /// Search and chosen row of the hidden parts in Settings.
    hidden_query: TextField,
    hidden_query_focused: bool,
    hidden_row: usize,
    hidden_reveal: RevealRequest,
    history: ResourceHistories,
    process_history: ProcessHistory,
    notice: Option<(bool, String)>,
    notice_seq: u64,
    window_handle: Option<AnyWindowHandle>,
    query: TextField,
    query_focused: bool,
    run_query: String,
    paused: bool,
    focus: FocusHandle,
    list_scroll: UniformListScrollHandle,
    /// The process someone just went to. The lists sort themselves again with
    /// every update, so it stays in sight until the person does something.
    followed: Option<ProcessKey>,
    details_scroll: UniformListScrollHandle,
    services_scroll: UniformListScrollHandle,
    startup_scroll: UniformListScrollHandle,
    users_scroll: UniformListScrollHandle,
    process_h_scroll: ScrollHandle,
    details_h_scroll: ScrollHandle,
    services_h_scroll: ScrollHandle,
    startup_h_scroll: ScrollHandle,
    users_h_scroll: ScrollHandle,
    part_scrolls: PartScrolls,
    center_reveal: RevealRequest,
    /// The setting that the Command center opened.
    found_setting: Option<FoundSetting>,
    spots: Spots,
    logo: Option<AppLogo>,
    /// Toolbar buttons show only their icon.
    icon_toolbar: bool,
    resizing: Option<ResizeDrag>,
    preview_open: bool,
    preview_width: f32,
    preview_resizing: Option<PreviewResizeDrag>,
    graph_hover: Option<GraphHover>,
    icons: HashMap<Option<String>, Option<Arc<RenderImage>>>,
    preferences: UiPrefs,
    prefs_seq: u64,
    bounds_subscription: Option<Subscription>,
    appearance_subscription: Option<Subscription>,
    theme_mode: ThemeMode,
    colors: Colors,
    /// Set while someone chooses a color in Settings.
    color_edit: Option<ColorEdit>,
    scroll_bars: ScrollBarMode,
    shortcuts: Shortcuts,
    /// Set while someone changes a shortcut in Settings.
    key_edit: Option<KeyEdit>,
    confirm_end_task: bool,
    restore_last_page: bool,
    refresh_ms: u64,
    history_minutes: u32,
    /// Network use per app, once someone switched it on or off.
    network_use: Option<bool>,
    /// What Windows allowed when Oxet started. Kept, so the switch does not
    /// flip by itself later.
    network_at_start: NetworkAccess,
    refresh_interval: Arc<AtomicU64>,
    /// Tells the sampler which optional data the layout shows.
    data_needs: Arc<AtomicU32>,
    details_query: TextField,
    details_query_focused: bool,
    details_selected: Option<ProcessKey>,
    details_selected_heading: Option<&'static str>,
    services_query: TextField,
    services_query_focused: bool,
    services_selected: Option<String>,
    startup_query: TextField,
    startup_query_focused: bool,
    startup_selected: Option<StartupTarget>,
    startup_sort: (&'static str, bool),
    users_query: TextField,
    users_query_focused: bool,
    users_selected: Option<UserSelection>,
    users_collapsed: HashSet<u32>,
    users_expanded_groups: HashSet<ProcessKey>,
    users_sort: (&'static str, bool),
    layouts: LayoutSet,
    layout_store: LayoutStore,
    own_commands: CommandStore,
    settings_store: SettingsStore,
    outside: OutsideChanges,
    load_outside: bool,
    backup: Option<Backup>,
    /// What the notice about an AI tool offers.
    outside_notice: OutsideNotice,
    /// The last import, until Oxet closes.
    import_undo: Option<ImportUndo>,
    switcher: SwitcherPosition,
    /// The last save failed and the user has been told.
    save_failed: bool,
    switcher_menu: Option<SwitcherMenu>,
    /// Set while Customize mode is on.
    customize: Option<CustomizeState>,
    part_menu: Option<PartMenu>,
    /// Where the tab bar's own menu is open.
    bar_menu: Option<gpui::Point<Pixels>>,
    /// How the tabs were last drawn.
    bar_shape: BarShape,
    /// Layouts from before a quick hide, while its notice is showing.
    notice_undo: Option<QuickUndo>,
    updates: UpdateState,
}

fn process_targets(processes: &[&ProcessSnapshot]) -> Vec<ProcessTarget> {
    processes
        .iter()
        .map(|process| ProcessTarget {
            key: process.key,
            name: process.name.clone(),
            efficiency_mode: process.efficiency_mode,
        })
        .collect()
}

impl SpikeApp {
    fn new(
        snapshots: Receiver<Snapshot>,
        commands: Sender<AppCommand>,
        results: Receiver<ActionResult>,
        preferences: UiPrefs,
        refresh_interval: Arc<AtomicU64>,
        data_needs: Arc<AtomicU32>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                let rx = snapshots.clone();
                let next = cx
                    .background_spawn(async move { rx.recv_async().await.ok() })
                    .await;
                let Some(snapshot) = next else { break };
                if this
                    .update(cx, |this, cx| {
                        if !this.paused {
                            let first = this.snapshot.is_none();
                            this.apply_snapshot(snapshot);
                            if first {
                                this.first_look(cx);
                            }
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            loop {
                let rx = results.clone();
                let next = cx
                    .background_spawn(async move { rx.recv_async().await.ok() })
                    .await;
                let Some(result) = next else { break };
                if this
                    .update(cx, |this, cx| {
                        if result.relaunching {
                            let _ = this.save_now();
                            if let Some(handle) = this.window_handle {
                                let _ = cx.update_window(handle, |_, window, _| {
                                    window.remove_window();
                                });
                                // The elevated helper waits for this process to exit
                                // before taking over the single-instance lock. GPUI's
                                // queued quit can stall once the last window is removed,
                                // so post WM_QUIT directly to this UI thread.
                                #[cfg(windows)]
                                unsafe {
                                    windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                                }
                            } else {
                                this.show_notice(false, &result.message, cx);
                            }
                        } else {
                            this.show_notice(result.ok, &result.message, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let selected_resource = ResourceKey::from_pref(&preferences.perf_resource);
        let theme_mode = ThemeMode::from_pref(&preferences.theme);
        let scroll_bars = ScrollBarMode::from_pref(&preferences.scroll_bars);
        let confirm_end_task = preferences.confirm_end_task;
        let restore_last_page = preferences.restore_last_page;
        let network_use = preferences.network_use;
        let refresh_ms = preferences.refresh_ms;
        let history_minutes = sanitize_history_minutes(preferences.history_minutes);
        let preview_open = preferences.preview_open;
        let preview_width = clamp_preview_width(preferences.preview_width);
        refresh_interval.store(refresh_ms, Ordering::Relaxed);
        let (mut outside, changes) = OutsideChanges::new();
        cx.spawn(async move |this, cx| {
            // Ends with the window. Nothing arrives while the switch is off.
            while changes.recv_async().await.is_ok() {
                if this.update(cx, |this, cx| this.look_outside(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let load_outside = preferences.load_outside;
        let backup = preferences.backup.clone();
        let files = outside::folder();
        // Starting from what Oxet saved last makes later changes stand out.
        let kept = load_outside.then(Kept::load).flatten();
        let (kept_layouts, kept_settings, kept_commands) = match kept {
            Some(kept) => (Some(kept.layouts), Some(kept.settings), Some(kept.commands)),
            None => (None, None, None),
        };
        let mut settings_store = SettingsStore::new(files.join("settings.json"));
        let settings = settings_store.load(kept_settings);
        let colors = Colors::default()
            .with(&preferences.colors)
            .with(&settings.colors.unwrap_or_default());
        let shortcuts = Shortcuts::default()
            .with_usable(&preferences.shortcuts)
            .with_usable(&settings.shortcuts.unwrap_or_default());
        let theme_mode = settings
            .theme
            .map_or(theme_mode, |theme| ThemeMode::from_pref(&theme));
        let open_layout = settings
            .open_layout
            .unwrap_or_else(|| preferences.active_layout.clone());
        let commands_path = files.join("commands.json");
        let mut own_commands = kept_commands
            .and_then(|text| CommandStore::load_kept(commands_path.clone(), text))
            .unwrap_or_else(|| CommandStore::load(commands_path));
        let mut layout_store = LayoutStore::new(LayoutStore::default_dir());
        let shared = preferences.shared_settings();
        let loaded = kept_layouts
            .and_then(|texts| {
                let order = &preferences.layout_order;
                layout_store.load_kept(&texts, order, &open_layout, &shared)
            })
            .map(|set| Loaded {
                set,
                damaged: Vec::new(),
            })
            .unwrap_or_else(|| {
                layout_store.load(
                    &preferences.layout_order,
                    &open_layout,
                    &preferences.legacy_table(),
                    &shared,
                )
            });
        layout_store.shared = load_outside;
        settings_store.file.shared = load_outside;
        own_commands.file.shared = load_outside;
        outside.watch(load_outside, &files);
        if load_outside {
            skill::renew_all();
        }
        let switcher = SwitcherPosition::from_pref(&preferences.switcher);
        let last_view = if preferences.restore_last_page {
            View::from_pref(preferences.view).unwrap_or(View::Processes)
        } else {
            View::Processes
        };
        let view = view_after_layout_change(last_view, &loaded.set.active().content);
        let this_later = cx.weak_entity();
        Self::watch_updates(cx);
        cx.on_app_quit(|this, _| {
            // Changes made just before closing are still waiting for the timer.
            this.customize = None;
            let _ = this.save_now();
            async {}
        })
        .detach();
        // Closing the window releases this view before the app quits, so the
        // handler above only covers signing out of Windows.
        cx.on_release(|this, _| {
            this.customize = None;
            let _ = this.save_now();
        })
        .detach();
        let mut damaged = loaded.damaged;
        if own_commands.is_damaged() {
            damaged.push("commands.json".to_string());
        }
        if !damaged.is_empty() {
            let message = format!(
                "Could not read these files, so they were skipped: {}",
                damaged.join(", ")
            );
            cx.defer(move |cx| {
                let _ = this_later.update(cx, |this: &mut Self, cx| {
                    this.show_notice(false, &message, cx)
                });
            });
        }
        let update_channel = channel_from_pref(&preferences.update_channel);
        Self {
            snapshot: None,
            processes: Vec::new(),
            rows: Vec::new(),
            expanded: HashSet::new(),
            closed_branches: HashSet::new(),
            selected: None,
            selected_heading: None,
            group_menu: None,
            priority_menu: None,
            commands: CommandGate::new(commands),
            menu: None,
            menu_wait: None,
            modal: ModalState::None,
            view,
            selected_resource,
            device_menu: None,
            hidden_query: TextField::default(),
            hidden_query_focused: false,
            hidden_row: 0,
            hidden_reveal: RevealRequest::default(),
            history: ResourceHistories::new(),
            process_history: ProcessHistory::new(),
            notice: None,
            notice_seq: 0,
            window_handle: None,
            query: TextField::default(),
            query_focused: false,
            run_query: String::new(),
            paused: false,
            focus: cx.focus_handle(),
            list_scroll: UniformListScrollHandle::new(),
            followed: None,
            details_scroll: UniformListScrollHandle::new(),
            services_scroll: UniformListScrollHandle::new(),
            startup_scroll: UniformListScrollHandle::new(),
            users_scroll: UniformListScrollHandle::new(),
            process_h_scroll: ScrollHandle::new(),
            details_h_scroll: ScrollHandle::new(),
            services_h_scroll: ScrollHandle::new(),
            startup_h_scroll: ScrollHandle::new(),
            users_h_scroll: ScrollHandle::new(),
            part_scrolls: PartScrolls::default(),
            center_reveal: RevealRequest::default(),
            found_setting: None,
            spots: Spots::default(),
            logo: None,
            icon_toolbar: false,
            resizing: None,
            preview_open,
            preview_width,
            preview_resizing: None,
            graph_hover: None,
            icons: HashMap::new(),
            preferences,
            prefs_seq: 0,
            bounds_subscription: None,
            appearance_subscription: None,
            theme_mode,
            colors,
            color_edit: None,
            scroll_bars,
            shortcuts,
            key_edit: None,
            confirm_end_task,
            restore_last_page,
            refresh_ms,
            history_minutes,
            network_use,
            network_at_start: NetworkAccess::NeedsSetup,
            refresh_interval,
            data_needs,
            details_query: TextField::default(),
            details_query_focused: false,
            details_selected: None,
            details_selected_heading: None,
            services_query: TextField::default(),
            services_query_focused: false,
            services_selected: None,
            startup_query: TextField::default(),
            startup_query_focused: false,
            startup_selected: None,
            startup_sort: ("name", false),
            users_query: TextField::default(),
            users_query_focused: false,
            users_selected: None,
            users_collapsed: HashSet::new(),
            users_expanded_groups: HashSet::new(),
            users_sort: ("cpu", true),
            layouts: loaded.set,
            layout_store,
            own_commands,
            settings_store,
            outside,
            load_outside,
            backup,
            outside_notice: OutsideNotice::default(),
            import_undo: None,
            switcher,
            save_failed: false,
            switcher_menu: None,
            customize: None,
            part_menu: None,
            bar_menu: None,
            bar_shape: BarShape::new(TabBar::default(), 0.0),
            notice_undo: None,
            updates: UpdateState::new(update_channel),
        }
    }

    fn show_notice(&mut self, ok: bool, message: &str, cx: &mut Context<Self>) {
        self.show_notice_for(NOTICE_DURATION, ok, message, cx);
    }

    /// The person did not ask for this one, so it stays longer.
    fn show_outside_notice(
        &mut self,
        ok: bool,
        message: &str,
        offers: OutsideNotice,
        cx: &mut Context<Self>,
    ) {
        self.show_notice_for(NOTICE_DURATION * 3, ok, message, cx);
        self.outside_notice = offers;
    }

    fn show_notice_for(&mut self, time: Duration, ok: bool, message: &str, cx: &mut Context<Self>) {
        self.notice_seq = self.notice_seq.wrapping_add(1);
        let seq = self.notice_seq;
        self.notice = Some((ok, message.to_string()));
        self.notice_undo = None;
        self.outside_notice = OutsideNotice::default();
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            let _ = this.update(cx, |this, cx| {
                if this.notice_seq == seq {
                    this.notice = None;
                    this.notice_undo = None;
                    this.outside_notice = OutsideNotice::default();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn current_preferences(&self) -> UiPrefs {
        let mut preferences = self.preferences.clone();
        preferences.view = self.view.pref_value();
        preferences.perf_resource = self.selected_resource.pref_value();
        preferences.theme = self.theme_mode.pref_value().to_string();
        preferences.scroll_bars = self.scroll_bars.pref_value().to_string();
        preferences.colors = self.kept_colors().entries();
        preferences.shortcuts = self.shortcuts.entries();
        preferences.confirm_end_task = self.confirm_end_task;
        preferences.restore_last_page = self.restore_last_page;
        preferences.refresh_ms = self.refresh_ms;
        preferences.history_minutes = self.history_minutes;
        preferences.preview_open = self.preview_open;
        preferences.preview_width = self.preview_width;
        preferences.network_use = self.network_use;
        preferences.load_outside = self.load_outside;
        preferences.backup = self.backup.clone();
        preferences.active_layout = self.layouts.active().id.clone();
        preferences.layout_order = self
            .layouts
            .layouts()
            .iter()
            .map(|layout| layout.id.clone())
            .collect();
        preferences.switcher = self.switcher.pref_value().to_string();
        let kept = &preferences.layout_order;
        preferences
            .closed_headings
            .retain(|layout, closed| !closed.is_empty() && kept.contains(layout));
        preferences
    }

    fn set_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        if view == View::Settings {
            self.finish_customizing(cx);
        }
        if self.view != view {
            self.view = view;
            self.menu = None;
            self.followed = None;
            self.graph_hover = None;
            self.modal = ModalState::None;
            for field in [
                SearchField::Processes,
                SearchField::Details,
                SearchField::Services,
                SearchField::HiddenParts,
            ] {
                self.set_search_focus(field, false);
            }
            self.found_setting = None;
            // Settings starts at the top.
            self.part_scrolls.settings = ScrollHandle::new();
            self.key_edit = None;
            self.color_edit = None;
            self.persist_preferences(cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Open Settings at one of its titles.
    fn show_setting(&mut self, title: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_view(View::Settings, window, cx);
        let reveal = RevealRequest::default();
        reveal.set(true);
        self.found_setting = Some(FoundSetting {
            title,
            reveal,
            scroll: self.part_scrolls.settings.clone(),
        });
    }

    /// Go to the process that started this one, on the same page if possible.
    fn select_parent(
        &mut self,
        process: &ProcessSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        match parent_of(&self.processes, process).map(|parent| parent.key) {
            None => {
                let text = format!(
                    "The process that started {} is not running anymore.",
                    process.display_name()
                );
                self.show_notice(false, &text, cx);
            }
            Some(parent) if self.view == View::Details => self.show_in_details(parent, window, cx),
            Some(parent) => self.show_process(parent, window, cx),
        }
    }

    /// Go to a process in Processes, or in Details if that is hidden.
    fn show_process(&mut self, key: ProcessKey, window: &mut Window, cx: &mut Context<Self>) {
        if shown_tab(Page::Processes, &self.layouts.active().content).is_some() {
            self.show_in_processes(key, window, cx);
        } else {
            self.show_in_details(key, window, cx);
        }
    }

    /// Open Details with a process selected.
    fn show_in_details(&mut self, key: ProcessKey, window: &mut Window, cx: &mut Context<Self>) {
        self.details_query.clear();
        self.set_view(View::Details, window, cx);
        self.details_selected = Some(key);
        self.details_selected_heading = None;
        self.followed = Some(key);
        if let Some(section) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.processes.iter().find(|p| p.key == key))
            .map(details_section_id)
            && self.preferences.details_closed_headings.remove(section)
        {
            self.persist_preferences(cx);
        }
        let (rows, _) = self.details_rows();
        if let Some(index) = rows
            .iter()
            .position(|row| row.process().is_some_and(|process| process.key == key))
        {
            self.details_scroll
                .scroll_to_item(index, ScrollStrategy::Center);
        }
    }

    fn persist_preferences(&mut self, cx: &mut Context<Self>) {
        self.preferences = self.current_preferences();
        self.prefs_seq = self.prefs_seq.wrapping_add(1);
        let seq = self.prefs_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.prefs_seq == seq {
                    let saved = this.save_now();
                    if this.layout_store.has_waiting() {
                        this.look_later(cx);
                    }
                    if saved.is_err() && !this.save_failed {
                        this.show_notice(
                            false,
                            "Could not save your layout. Changes will be lost when Oxet closes.",
                            cx,
                        );
                    }
                    this.save_failed = saved.is_err();
                }
            });
        })
        .detach();
    }

    /// Change layouts, then redraw and save.
    fn update_layouts(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut LayoutSet)) {
        self.notice_undo = None;
        change(&mut self.layouts);
        self.after_layout_change();
        self.persist_preferences(cx);
        cx.notify();
    }

    /// Optional data in the snapshot on screen.
    fn collected(&self) -> DataNeeds {
        let collected = self
            .snapshot
            .as_ref()
            .map_or(DataNeeds::NONE, |snapshot| snapshot.collected);
        if self.network_tracking() {
            collected
        } else {
            // Switched off, so there is nothing to wait for.
            collected.union(DataNeeds::PROCESS_NETWORK)
        }
    }

    /// Tell the sampler what to collect from now on.
    fn request_data(&self) {
        let mut needs = self.layouts.active().content.needs();
        if self.preview_open {
            needs = needs.union(DataNeeds::DETAILS).union(DataNeeds::GPU);
            if self.network_tracking() {
                needs = needs.union(DataNeeds::PROCESS_NETWORK);
            }
        }
        let needs = wanted_data(needs, self.network_tracking());
        self.data_needs.store(needs.bits(), Ordering::Relaxed);
    }

    fn after_layout_change(&mut self) {
        self.request_data();
        for field in [
            SearchField::Processes,
            SearchField::Details,
            SearchField::Services,
        ] {
            let (query, focused) = self.search_state(field);
            let keeps =
                focused && search_keeps_focus(&self.layouts.active().content, field, query.text());
            self.set_search_focus(field, keeps);
        }
        let view = view_after_layout_change(self.view, &self.layouts.active().content);
        if self.view != view {
            self.view = view;
            self.menu = None;
        }
        self.rebuild_rows();
    }

    /// What `settings.json` says besides the open layout.
    fn chosen(&self) -> Chosen {
        Chosen {
            theme: self.theme_mode,
            colors: self.kept_colors(),
            shortcuts: self.shortcuts.clone(),
        }
    }

    /// Write settings and layouts without waiting for the timer.
    fn save_now(&mut self) -> std::io::Result<()> {
        self.preferences = self.current_preferences();
        let settings = self.preferences.save();
        // Deleted layouts can still be undone while customizing.
        let layouts = self
            .layout_store
            .save(&self.layouts, self.customize.is_none());
        let shared = self.settings_store.save(&self.chosen(), &self.layouts);
        self.keep_texts();
        settings.and(layouts).and(shared.map(|_| ()))
    }

    fn capture_window_bounds(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
            WindowBounds::Windowed(bounds) => (bounds, false),
        };
        let mut saved = SavedWindow {
            x: bounds.origin.x.as_f32(),
            y: bounds.origin.y.as_f32(),
            width: bounds.size.width.as_f32(),
            height: bounds.size.height.as_f32(),
            maximized,
        };
        #[cfg(windows)]
        if let Some(outer) = current_window_rect(maximized) {
            saved = outer;
        }
        if let Some(existing) = &self.preferences.window {
            let unchanged = (existing.x - saved.x).abs() < 0.5
                && (existing.y - saved.y).abs() < 0.5
                && (existing.width - saved.width).abs() < 0.5
                && (existing.height - saved.height).abs() < 0.5
                && existing.maximized == saved.maximized;
            if unchanged {
                return;
            }
        }
        self.preferences.window = Some(saved);
        self.persist_preferences(cx);
    }

    fn resolve_icon(&mut self, path: Option<&str>) -> Option<Arc<RenderImage>> {
        let key = path.map(str::to_string);
        if let Some(icon) = self.icons.get(&key) {
            return icon.clone();
        }
        let icon = load_icon(path);
        self.icons.insert(key, icon.clone());
        icon
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        if self.snapshot.is_none() {
            self.network_at_start = snapshot.system.integration.network_access;
            self.request_data();
        }
        let clock = local_seconds_of_day();
        self.history
            .record(&snapshot.system, snapshot.collected, clock);
        if self.process_history_needed() {
            self.process_history.record_at(
                &snapshot.processes,
                snapshot.collected,
                self.history_minutes,
                self.refresh_ms,
                clock,
            );
        } else {
            self.process_history.clear();
        }
        self.processes.clear();
        self.processes.extend(snapshot.processes.iter().cloned());
        self.snapshot = Some(snapshot);
        self.rebuild_rows();
        self.describe_devices();
        self.keep_in_sight();
    }

    /// Scroll to the process someone just went to if it moved away.
    fn keep_in_sight(&mut self) {
        let Some(key) = self.followed else {
            return;
        };
        let (selected, index, scroll) = match self.view {
            View::Processes => (
                self.selected,
                self.rows
                    .iter()
                    .position(|row| row.process_key() == Some(key)),
                &self.list_scroll,
            ),
            View::Details => (
                self.details_selected,
                self.details_rows()
                    .0
                    .iter()
                    .position(|row| row.process().is_some_and(|process| process.key == key)),
                &self.details_scroll,
            ),
            _ => return,
        };
        match index {
            // Nothing moves as long as the row can be seen.
            Some(index) if selected == Some(key) => {
                scroll.scroll_to_item(index, ScrollStrategy::Center);
            }
            _ => self.followed = None,
        }
    }

    fn tree_targets_for(&self, data: &FlatProcess) -> Vec<ProcessTarget> {
        let Some(snapshot) = &self.snapshot else {
            return data.targets.clone();
        };
        // The end-task message names the first target.
        let mut roots = vec![data.process.key];
        roots.extend(
            data.targets
                .iter()
                .map(|target| target.key)
                .filter(|key| *key != data.process.key),
        );
        process_targets(&process_tree(&snapshot.processes, &roots))
    }

    /// Details sorting of the active layout.
    fn details_sort(&self) -> (DetailsColumn, bool) {
        let sort = &self.layouts.active().content.details_sort;
        let column = DetailsColumn::from_part_id(&sort.column).unwrap_or(DetailsColumn::Name);
        (column, sort.descending)
    }

    fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        if self.theme_mode != mode {
            self.theme_mode = mode;
            self.persist_preferences(cx);
            cx.notify();
        }
    }

    fn set_scroll_bars(&mut self, mode: ScrollBarMode, cx: &mut Context<Self>) {
        if self.scroll_bars != mode {
            self.scroll_bars = mode;
            self.persist_preferences(cx);
            cx.notify();
        }
    }

    /// Per-process history is only recorded while a feature (such as the
    /// preview pane or history export) actively needs it.
    fn process_history_needed(&self) -> bool {
        self.preview_open
    }

    fn set_refresh_ms(&mut self, refresh_ms: u64, cx: &mut Context<Self>) {
        if !matches!(refresh_ms, 1000 | 2000 | 5000) || self.refresh_ms == refresh_ms {
            return;
        }
        self.refresh_ms = refresh_ms;
        self.refresh_interval.store(refresh_ms, Ordering::Relaxed);
        self.process_history
            .configure(self.history_minutes, self.refresh_ms);
        self.persist_preferences(cx);
        cx.notify();
    }

    fn set_history_minutes(&mut self, minutes: u32, cx: &mut Context<Self>) {
        let minutes = sanitize_history_minutes(minutes);
        if self.history_minutes == minutes {
            return;
        }
        self.history_minutes = minutes;
        self.process_history
            .configure(self.history_minutes, self.refresh_ms);
        self.persist_preferences(cx);
        cx.notify();
    }

    fn set_confirm_end_task(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.confirm_end_task != enabled {
            self.confirm_end_task = enabled;
            self.persist_preferences(cx);
            cx.notify();
        }
    }

    fn set_restore_last_page(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.restore_last_page != enabled {
            self.restore_last_page = enabled;
            self.persist_preferences(cx);
            cx.notify();
        }
    }

    fn reset_layout(&mut self, cx: &mut Context<Self>) {
        self.layouts.reset_active();
        self.open_all_headings();
        self.after_layout_change();
        self.persist_preferences(cx);
        self.show_notice(true, "Layout reset.", cx);
        cx.notify();
    }

    fn reset_all_settings(&mut self, cx: &mut Context<Self>) {
        let window = self.preferences.window.clone();
        let defaults = UiPrefs {
            window,
            ..UiPrefs::default()
        };
        self.preferences = defaults;
        self.theme_mode = ThemeMode::Dark;
        self.scroll_bars = ScrollBarMode::default();
        self.shortcuts = Shortcuts::default();
        self.key_edit = None;
        self.colors = Colors::default();
        self.color_edit = None;
        self.confirm_end_task = true;
        self.restore_last_page = true;
        self.refresh_ms = 1000;
        self.history_minutes = DEFAULT_HISTORY_MINUTES;
        self.preview_open = true;
        self.preview_width = DEFAULT_PREVIEW_WIDTH;
        self.preview_resizing = None;
        self.process_history.clear();
        self.network_use = None;
        self.set_load_outside(false, cx);
        self.refresh_interval.store(1000, Ordering::Relaxed);
        self.layouts.reset_built_ins();
        self.switcher = SwitcherPosition::default();
        self.selected_resource = ResourceKey::Cpu;
        self.view = View::Processes;
        self.after_layout_change();
        self.persist_preferences(cx);
        self.show_notice(true, "Settings reset to defaults.", cx);
        cx.notify();
    }

    fn send_command(&mut self, command: AppCommand, cx: &mut Context<Self>) {
        match self.commands.send(command) {
            Ok(()) => {}
            Err(GateError::Customizing) => {
                self.show_notice(false, "Finish customizing first.", cx);
            }
            Err(GateError::WorkerGone) => {
                self.show_notice(false, "Action worker unavailable", cx);
            }
        }
        self.menu = None;
        self.modal = ModalState::None;
        cx.notify();
    }

    fn open_menu(&mut self, key: ProcessKey, x: Pixels, y: Pixels, cx: &mut Context<Self>) {
        let Some(row) = self
            .rows
            .iter()
            .find(|row| row.process_key() == Some(key))
            .cloned()
        else {
            return;
        };
        let Some(data) = row.process() else { return };
        self.select_process(key);
        self.modal = ModalState::None;
        let tree_targets = self.tree_targets_for(data);
        self.menu_wait = None;
        self.menu = Some(MenuState {
            source: MenuSource::Processes,
            x,
            y,
            group_root: data.group_root,
            has_children: data.has_children || data.group_size > 1,
            expanded: self.is_open(data.group_root),
            targets: data.targets.clone(),
            tree_targets,
            process: data.process.clone(),
            has_parent: parent_of(&self.processes, &data.process).is_some(),
            efficiency_enabled: !data.targets.iter().all(|t| t.efficiency_mode),
            row: None,
            submenu: None,
        });
        cx.notify();
    }

    fn selected_row(&self) -> Option<FlatProcess> {
        let key = self.selected?;
        self.rows
            .iter()
            .find(|row| row.process_key() == Some(key))
            .and_then(|row| row.process().cloned())
    }

    fn request_end_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = self.selected_row() else {
            return;
        };
        self.open_end_dialog(&data.process, data.targets, false, window, cx);
    }

    fn open_end_dialog(
        &mut self,
        process: &ProcessSnapshot,
        targets: Vec<ProcessTarget>,
        tree: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        if !self.confirm_end_task {
            self.send_command(AppCommand::EndTask { targets }, cx);
            return;
        }
        let main = ProcessTarget {
            key: process.key,
            name: process.name.clone(),
            efficiency_mode: process.efficiency_mode,
        };
        let prompt = end_task_prompt(&process.display_name(), &main, &targets, tree);
        self.modal = ModalState::EndTask { prompt, targets };
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn toggle_selected_efficiency(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.selected_row() else {
            return;
        };
        let enabled = !data.targets.iter().all(|t| t.efficiency_mode);
        self.send_command(
            AppCommand::SetEfficiencyMode {
                targets: data.targets,
                enabled,
            },
            cx,
        );
    }

    fn open_run_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.run_query.clear();
        self.modal = ModalState::RunTask { admin: false };
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn submit_run_task(&mut self, cx: &mut Context<Self>) {
        let command = self.run_query.trim().to_string();
        if command.is_empty() {
            return;
        }
        let admin = matches!(self.modal, ModalState::RunTask { admin: true });
        self.run_query.clear();
        let command = if admin {
            AppCommand::RunNewTaskElevated { command }
        } else {
            AppCommand::RunNewTask { command }
        };
        self.send_command(command, cx);
    }

    fn copy_details(&mut self, process: &ProcessSnapshot, cx: &mut Context<Self>) {
        let details = process_details(process, self.collected());
        cx.write_to_clipboard(ClipboardItem::new_string(details));
        self.show_notice(true, "Process details copied to the clipboard.", cx);
    }

    fn filtered_details(&self) -> Vec<ProcessSnapshot> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let query = self.details_query.text().trim().to_ascii_lowercase();
        let mut rows: Vec<ProcessSnapshot> = snapshot
            .processes
            .iter()
            .filter(|process| process_matches(process, &query))
            .cloned()
            .collect();
        let (column, descending) = self.details_sort();
        rows.sort_by(|a, b| {
            let order = match column {
                DetailsColumn::Name => compare_text(&a.name, &b.name),
                DetailsColumn::Pid => a.key.pid.cmp(&b.key.pid),
                DetailsColumn::Status => a.details.suspended.cmp(&b.details.suspended),
                DetailsColumn::User => {
                    compare_option_text(&a.details.user_name, &b.details.user_name)
                }
                DetailsColumn::Cpu => compare_f32(a.cpu_percent, b.cpu_percent),
                DetailsColumn::Memory => a
                    .private_working_set_bytes
                    .cmp(&b.private_working_set_bytes),
                DetailsColumn::Commit => a.details.commit_bytes.cmp(&b.details.commit_bytes),
                DetailsColumn::PagedPool => {
                    a.details.paged_pool_bytes.cmp(&b.details.paged_pool_bytes)
                }
                DetailsColumn::NonpagedPool => a
                    .details
                    .nonpaged_pool_bytes
                    .cmp(&b.details.nonpaged_pool_bytes),
                DetailsColumn::Priority => a.details.priority.cmp(&b.details.priority),
                DetailsColumn::CpuTime => a.details.cpu_time_100ns.cmp(&b.details.cpu_time_100ns),
                DetailsColumn::Threads => a.details.thread_count.cmp(&b.details.thread_count),
                DetailsColumn::Handles => a.details.handle_count.cmp(&b.details.handle_count),
                DetailsColumn::Platform => {
                    compare_option_text(&a.details.platform, &b.details.platform)
                }
                DetailsColumn::Architecture => {
                    compare_option_text(&a.details.architecture, &b.details.architecture)
                }
                DetailsColumn::StartTime => a.key.start_time_100ns.cmp(&b.key.start_time_100ns),
                DetailsColumn::Path => compare_option_text(&a.executable_path, &b.executable_path),
                DetailsColumn::CommandLine => {
                    compare_option_text(&a.details.command_line, &b.details.command_line)
                }
            };
            let order = if descending { order.reverse() } else { order };
            order
                .then_with(|| compare_text(&a.name, &b.name))
                .then_with(|| a.key.pid.cmp(&b.key.pid))
        });
        rows
    }

    fn filtered_services(&self) -> Vec<ServiceSnapshot> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let query = self.services_query.text().trim().to_ascii_lowercase();
        snapshot
            .system
            .services
            .iter()
            .filter(|service| service_matches(service, &query))
            .cloned()
            .collect()
    }

    fn filtered_startup_apps(&self) -> Vec<StartupAppSnapshot> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let query = self.startup_query.text().trim().to_ascii_lowercase();
        let mut apps: Vec<StartupAppSnapshot> = snapshot
            .system
            .startup_apps
            .iter()
            .filter(|item| startup_matches(item, &query))
            .cloned()
            .collect();
        let (column, descending) = self.startup_sort;
        apps.sort_by(|a, b| {
            let primary = match column {
                "publisher" => a
                    .publisher
                    .to_ascii_lowercase()
                    .cmp(&b.publisher.to_ascii_lowercase()),
                "status" => a.status.cmp(&b.status),
                "source" => a.target.source.label().cmp(b.target.source.label()),
                "command" => a
                    .command
                    .to_ascii_lowercase()
                    .cmp(&b.command.to_ascii_lowercase()),
                _ => a
                    .name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase()),
            };
            let ordered = if descending {
                primary.reverse()
            } else {
                primary
            };
            ordered
                .then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                })
                .then_with(|| a.target.cmp(&b.target))
        });
        apps
    }

    fn toggle_startup_sort(&mut self, column: &'static str, cx: &mut Context<Self>) {
        if self.startup_sort.0 == column {
            self.startup_sort.1 = !self.startup_sort.1;
        } else {
            self.startup_sort = (column, false);
        }
        cx.notify();
    }

    fn select_startup_row(
        &mut self,
        offset: isize,
        absolute: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let apps = self.filtered_startup_apps();
        if apps.is_empty() {
            return;
        }
        let current = self
            .startup_selected
            .as_ref()
            .and_then(|target| apps.iter().position(|item| &item.target == target));
        let next = match absolute {
            Some(0) => 0,
            Some(_) => apps.len() - 1,
            None => match current {
                Some(position) => {
                    (position as isize + offset).clamp(0, apps.len() as isize - 1) as usize
                }
                None => {
                    if offset >= 0 {
                        0
                    } else {
                        apps.len() - 1
                    }
                }
            },
        };
        self.startup_selected = Some(apps[next].target.clone());
        self.set_search_focus(SearchField::StartupApps, false);
        self.startup_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn selected_startup_app(&self) -> Option<StartupAppSnapshot> {
        let target = self.startup_selected.as_ref()?;
        let query = self.startup_query.text().trim().to_ascii_lowercase();
        let apps = &self.snapshot.as_ref()?.system.startup_apps;
        listed_startup_app(apps, target, &query).cloned()
    }

    fn set_startup_app_enabled(
        &mut self,
        item: &StartupAppSnapshot,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        self.send_command(
            AppCommand::SetStartupAppEnabled {
                target: item.target.clone(),
                display_name: item.name.clone(),
                enabled,
            },
            cx,
        );
    }

    fn filtered_user_rows(&self) -> Vec<UserRow> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let query = self.users_query.text().trim().to_ascii_lowercase();
        let (column, descending) = self.users_sort;
        let group_sort = tm_core::ProcessSort {
            column: match column {
                "cpu" => tm_core::ProcessSortColumn::CpuPercent,
                "ram" => tm_core::ProcessSortColumn::Ram,
                "disk" => tm_core::ProcessSortColumn::Disk,
                "network" => tm_core::ProcessSortColumn::Network,
                "gpu" => tm_core::ProcessSortColumn::Gpu,
                "status" => tm_core::ProcessSortColumn::Status,
                _ => tm_core::ProcessSortColumn::Name,
            },
            direction: if descending {
                tm_core::SortDirection::Descending
            } else {
                tm_core::SortDirection::Ascending
            },
        };

        let mut sessions_with_data = Vec::with_capacity(snapshot.system.users.len());
        for session in &snapshot.system.users {
            let mut procs: Vec<ProcessSnapshot> = snapshot
                .processes
                .iter()
                .filter(|p| p.session_id == session.session_id)
                .cloned()
                .collect();

            let mut cpu = 0.0_f32;
            let mut ram: Option<u64> = None;
            let mut disk = 0.0_f64;
            let mut net_total = 0.0_f64;
            let mut has_net = false;
            let mut gpu_total = 0.0_f32;
            let mut has_gpu = false;
            for p in &procs {
                cpu += p.cpu_percent;
                if let Some(bytes) = p.private_working_set_bytes {
                    ram = Some(ram.unwrap_or(0).saturating_add(bytes));
                }
                disk += p.disk_bytes_per_sec;
                if let Some(net) = p.network_megabits_per_sec {
                    has_net = true;
                    net_total += net;
                }
                if let Some(gpu) = p.gpu_percent {
                    has_gpu = true;
                    gpu_total += gpu;
                }
            }
            let total_count = procs.len();
            let session_hit = user_session_matches(session, &query);
            if !query.is_empty() && !session_hit {
                procs.retain(|p| process_matches(p, &query));
                if procs.is_empty() {
                    continue;
                }
            }

            let groups = tm_core::build_process_groups(&procs, group_sort);
            sessions_with_data.push((
                session.clone(),
                total_count,
                cpu.clamp(0.0, 100.0),
                ram,
                disk,
                has_net.then_some(net_total),
                has_gpu.then_some(gpu_total.clamp(0.0, 100.0)),
                groups,
            ));
        }

        sessions_with_data.sort_by(|a, b| {
            let primary = match column {
                "session_id" => a.0.session_id.cmp(&b.0.session_id),
                "status" => a.0.state.cmp(&b.0.state),
                "client" => {
                    a.0.client_name
                        .to_ascii_lowercase()
                        .cmp(&b.0.client_name.to_ascii_lowercase())
                }
                "cpu" => a.2.total_cmp(&b.2),
                "ram" => a.3.cmp(&b.3),
                "disk" => a.4.total_cmp(&b.4),
                "network" => a.5.unwrap_or(-1.0).total_cmp(&b.5.unwrap_or(-1.0)),
                "gpu" => a.6.unwrap_or(-1.0).total_cmp(&b.6.unwrap_or(-1.0)),
                _ => {
                    a.0.user_name
                        .to_ascii_lowercase()
                        .cmp(&b.0.user_name.to_ascii_lowercase())
                }
            };
            let ordered = if descending {
                primary.reverse()
            } else {
                primary
            };
            ordered.then_with(|| a.0.session_id.cmp(&b.0.session_id))
        });

        let mut rows = Vec::new();
        for (
            session,
            process_count,
            cpu_percent,
            ram_bytes,
            disk_bytes_per_sec,
            network_mbps,
            gpu_percent,
            groups,
        ) in sessions_with_data
        {
            let expanded = !query.is_empty() || !self.users_collapsed.contains(&session.session_id);
            rows.push(UserRow::Session {
                session,
                process_count,
                cpu_percent,
                ram_bytes,
                disk_bytes_per_sec,
                network_mbps,
                gpu_percent,
                expanded,
            });
            if expanded {
                for group in groups {
                    let has_children = group.members.len() > 1;
                    let group_open = has_children
                        && (!query.is_empty() || self.users_expanded_groups.contains(&group.root));
                    let member_refs: Vec<&ProcessSnapshot> = group.members.iter().collect();
                    let group_targets = process_targets(&member_refs);
                    let icon = self
                        .icons
                        .get(&group.aggregate.executable_path)
                        .cloned()
                        .flatten();
                    rows.push(UserRow::Process {
                        process: Box::new(group.aggregate),
                        targets: group_targets,
                        icon,
                        is_root: true,
                        has_children,
                        expanded: group_open,
                        depth: 0,
                    });
                    if group_open {
                        for member in group.members {
                            let targets = process_targets(&[&member]);
                            let icon = self.icons.get(&member.executable_path).cloned().flatten();
                            rows.push(UserRow::Process {
                                process: Box::new(member),
                                targets,
                                icon,
                                is_root: false,
                                has_children: false,
                                expanded: false,
                                depth: 1,
                            });
                        }
                    }
                }
            }
        }
        rows
    }

    fn toggle_users_sort(&mut self, column: &'static str, cx: &mut Context<Self>) {
        if self.users_sort.0 == column {
            self.users_sort.1 = !self.users_sort.1;
        } else {
            let desc = matches!(column, "cpu" | "ram" | "disk" | "network" | "gpu");
            self.users_sort = (column, desc);
        }
        cx.notify();
    }

    fn toggle_user_session_expanded(&mut self, session_id: u32, cx: &mut Context<Self>) {
        if !self.users_collapsed.remove(&session_id) {
            self.users_collapsed.insert(session_id);
        }
        cx.notify();
    }

    fn toggle_user_group_expanded(&mut self, root: ProcessKey, cx: &mut Context<Self>) {
        if !self.users_expanded_groups.remove(&root) {
            self.users_expanded_groups.insert(root);
        }
        cx.notify();
    }

    fn select_user_row(&mut self, offset: isize, absolute: Option<usize>, cx: &mut Context<Self>) {
        let rows = self.filtered_user_rows();
        if rows.is_empty() {
            return;
        }
        let current = self
            .users_selected
            .and_then(|sel| rows.iter().position(|row| row.selection() == sel));
        let next = match absolute {
            Some(0) => 0,
            Some(_) => rows.len() - 1,
            None => match current {
                Some(position) => {
                    (position as isize + offset).clamp(0, rows.len() as isize - 1) as usize
                }
                None => {
                    if offset >= 0 {
                        0
                    } else {
                        rows.len() - 1
                    }
                }
            },
        };
        self.users_selected = Some(rows[next].selection());
        self.set_search_focus(SearchField::Users, false);
        self.users_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn selected_user_session(&self) -> Option<UserSessionSnapshot> {
        let UserSelection::Session(sid) = self.users_selected? else {
            return None;
        };
        self.snapshot
            .as_ref()?
            .system
            .users
            .iter()
            .find(|s| s.session_id == sid)
            .cloned()
    }

    fn selected_user_process(&self) -> Option<(ProcessSnapshot, Vec<ProcessTarget>)> {
        let UserSelection::Process(key) = self.users_selected? else {
            return None;
        };
        self.filtered_user_rows()
            .into_iter()
            .find_map(|row| match row {
                UserRow::Process {
                    process, targets, ..
                } if process.key == key => Some((*process, targets)),
                _ => None,
            })
    }

    fn request_user_session_action(
        &mut self,
        session: &UserSessionSnapshot,
        action: UserSessionAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.modal = ModalState::ConfirmUserSession {
            session_id: session.session_id,
            user_name: session.user_name.clone(),
            is_current: session.is_current,
            action,
        };
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn details_rows(&self) -> (Vec<DetailsRow>, usize) {
        let processes = self.filtered_details();
        let count = processes.len();
        let searching = !self.details_query.text().trim().is_empty();
        let rows = details_rows_grouped(
            &processes,
            &self.preferences.details_closed_headings,
            searching,
        );
        (rows, count)
    }

    pub(crate) fn toggle_details_heading(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if !self.preferences.details_closed_headings.remove(id) {
            self.preferences
                .details_closed_headings
                .insert(id.to_string());
        }
        self.persist_preferences(cx);
        cx.notify();
    }

    fn details_selected_index(&self, rows: &[DetailsRow]) -> Option<usize> {
        rows.iter().position(|row| match self.details_selected {
            Some(key) => row.process().is_some_and(|process| process.key == key),
            None => row.heading().is_some() && row.heading() == self.details_selected_heading,
        })
    }

    fn select_details_index(&mut self, rows: &[DetailsRow], index: usize, cx: &mut Context<Self>) {
        match rows.get(index) {
            Some(DetailsRow::Process(process)) => {
                self.details_selected = Some(process.key);
                self.details_selected_heading = None;
            }
            Some(DetailsRow::Section { id, .. }) => {
                self.details_selected = None;
                self.details_selected_heading = Some(*id);
            }
            None => return,
        }
        self.set_search_focus(SearchField::Details, false);
        self.details_scroll
            .scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn select_details_row(
        &mut self,
        offset: isize,
        absolute: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let (rows, _) = self.details_rows();
        if rows.is_empty() {
            return;
        }
        let current = self.details_selected_index(&rows);
        let next = match (absolute, current) {
            (Some(0), _) => 0,
            (Some(_), _) => rows.len() - 1,
            (None, Some(position)) => {
                (position as isize + offset).clamp(0, rows.len() as isize - 1) as usize
            }
            (None, None) if offset < 0 => rows.len() - 1,
            (None, None) => rows
                .iter()
                .position(|row| row.process().is_some())
                .unwrap_or(0),
        };
        self.select_details_index(&rows, next, cx);
    }

    fn toggle_selected_details_heading(&mut self, cx: &mut Context<Self>) {
        if !self.details_query.text().trim().is_empty() {
            return;
        }
        if let Some(id) = self.details_selected_heading {
            self.toggle_details_heading(id, cx);
        }
    }

    fn step_details_row(&mut self, inward: bool, cx: &mut Context<Self>) {
        let (rows, _) = self.details_rows();
        let Some(index) = self.details_selected_index(&rows) else {
            return;
        };
        let searching = !self.details_query.text().trim().is_empty();
        match &rows[index] {
            DetailsRow::Section { id, open, .. } => {
                if inward {
                    if !*open {
                        self.toggle_details_heading(id, cx);
                    } else if index + 1 < rows.len() {
                        self.select_details_index(&rows, index + 1, cx);
                    }
                } else if *open && !searching {
                    self.toggle_details_heading(id, cx);
                }
            }
            DetailsRow::Process(_) if !inward => {
                if let Some(heading_index) = rows[..index]
                    .iter()
                    .rposition(|row| row.heading().is_some())
                {
                    self.select_details_index(&rows, heading_index, cx);
                }
            }
            DetailsRow::Process(_) => {}
        }
    }

    fn select_service_row(
        &mut self,
        offset: isize,
        absolute: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let services = self.filtered_services();
        if services.is_empty() {
            return;
        }
        let current = self
            .services_selected
            .as_ref()
            .and_then(|name| services.iter().position(|service| &service.name == name));
        let next = match absolute {
            Some(0) => 0,
            Some(_) => services.len() - 1,
            None => match current {
                Some(position) => {
                    (position as isize + offset).clamp(0, services.len() as isize - 1) as usize
                }
                None => {
                    if offset >= 0 {
                        0
                    } else {
                        services.len() - 1
                    }
                }
            },
        };
        self.services_selected = Some(services[next].name.clone());
        self.set_search_focus(SearchField::Services, false);
        self.services_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn selected_detail(&self) -> Option<ProcessSnapshot> {
        let key = self.details_selected?;
        let query = self.details_query.text().trim().to_ascii_lowercase();
        let processes = &self.snapshot.as_ref()?.processes;
        listed_process(processes, key, &query).cloned()
    }

    fn selected_service(&self) -> Option<ServiceSnapshot> {
        let name = self.services_selected.as_deref()?;
        let query = self.services_query.text().trim().to_ascii_lowercase();
        let services = &self.snapshot.as_ref()?.system.services;
        listed_service(services, name, &query).cloned()
    }

    fn tree_targets_for_process(&self, process: &ProcessSnapshot) -> Vec<ProcessTarget> {
        let tree = self
            .snapshot
            .as_ref()
            .map(|snapshot| process_tree(&snapshot.processes, &[process.key]))
            .filter(|tree| !tree.is_empty())
            .unwrap_or_else(|| vec![process]);
        process_targets(&tree)
    }

    fn open_details_menu(
        &mut self,
        process: ProcessSnapshot,
        x: Pixels,
        y: Pixels,
        cx: &mut Context<Self>,
    ) {
        self.details_selected = Some(process.key);
        self.set_search_focus(SearchField::Details, false);
        self.modal = ModalState::None;
        let targets = vec![ProcessTarget {
            key: process.key,
            name: process.name.clone(),
            efficiency_mode: process.efficiency_mode,
        }];
        let tree_targets = self.tree_targets_for_process(&process);
        self.menu_wait = None;
        self.menu = Some(MenuState {
            source: MenuSource::Details,
            x,
            y,
            group_root: process.key,
            has_children: false,
            expanded: false,
            targets,
            tree_targets,
            has_parent: parent_of(&self.processes, &process).is_some(),
            efficiency_enabled: !process.efficiency_mode,
            process,
            row: None,
            submenu: None,
        });
        cx.notify();
    }

    fn request_service_action(
        &mut self,
        service: &ServiceSnapshot,
        action: ServiceAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ServiceAction::Start => {
                self.send_command(
                    AppCommand::ControlService {
                        name: service.name.clone(),
                        display_name: service.display_name.clone(),
                        action,
                    },
                    cx,
                );
            }
            ServiceAction::Stop | ServiceAction::Restart => {
                self.modal = ModalState::ConfirmService {
                    name: service.name.clone(),
                    display_name: service.display_name.clone(),
                    action,
                };
                window.focus(&self.focus, cx);
                cx.notify();
            }
        }
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let control = event.keystroke.modifiers.control;
        let alt = event.keystroke.modifiers.alt;
        let typed = event
            .keystroke
            .key_char
            .as_deref()
            .filter(|ch| !ch.chars().any(char::is_control));

        // The Enter that opened a dialog is not an answer to it.
        if event.is_held && key == "enter" && !matches!(self.modal, ModalState::None) {
            return;
        }
        match self.modal.clone() {
            ModalState::Center(_) => {
                self.handle_center_key(event, window, cx);
                return;
            }
            ModalState::RunTask { .. } => {
                if key == "escape" {
                    self.modal = ModalState::None;
                    self.run_query.clear();
                } else if key == "enter" {
                    self.submit_run_task(cx);
                } else if key == "backspace" {
                    self.run_query.pop();
                } else if alt && key.eq_ignore_ascii_case("a") {
                    if let ModalState::RunTask { admin } = &mut self.modal {
                        *admin = !*admin;
                    }
                } else if let Some(ch) = typed
                    && !control
                    && !alt
                {
                    self.run_query.push_str(ch);
                }
                cx.notify();
                return;
            }
            ModalState::EndTask { targets, .. } => {
                if key == "escape" {
                    self.modal = ModalState::None;
                } else if key == "enter" {
                    self.send_command(AppCommand::EndTask { targets }, cx);
                }
                cx.notify();
                return;
            }
            ModalState::Details { .. } => {
                if key == "escape" || key == "enter" {
                    self.modal = ModalState::None;
                    window.focus(&self.focus, cx);
                    cx.notify();
                }
                return;
            }
            ModalState::ConfirmService {
                name,
                display_name,
                action,
            } => {
                if key == "escape" {
                    self.modal = ModalState::None;
                    window.focus(&self.focus, cx);
                } else if key == "enter" {
                    self.send_command(
                        AppCommand::ControlService {
                            name,
                            display_name,
                            action,
                        },
                        cx,
                    );
                }
                cx.notify();
                return;
            }
            ModalState::ConfirmUserSession {
                session_id,
                user_name,
                action,
                ..
            } => {
                if key == "escape" {
                    self.modal = ModalState::None;
                    window.focus(&self.focus, cx);
                } else if key == "enter" {
                    self.send_command(
                        AppCommand::ControlUserSession {
                            session_id,
                            user_name,
                            action,
                        },
                        cx,
                    );
                }
                cx.notify();
                return;
            }
            ModalState::NetworkActivation => {
                if key == "escape" {
                    self.modal = ModalState::None;
                    window.focus(&self.focus, cx);
                } else if key == "enter" {
                    self.set_up_network(window, cx);
                }
                cx.notify();
                return;
            }
            ModalState::ToggleTaskManager { enable } => {
                if key == "escape" {
                    self.modal = ModalState::None;
                    window.focus(&self.focus, cx);
                } else if key == "enter" {
                    self.send_command(
                        AppCommand::SetTaskManagerReplacement { enabled: enable },
                        cx,
                    );
                }
                cx.notify();
                return;
            }
            ModalState::Share(_) => {
                self.handle_share_key(event, cx);
                return;
            }
            ModalState::Command(_) => {
                self.handle_draft_key(event, cx);
                return;
            }
            ModalState::RunOwn(_) => {
                if key == "escape" {
                    self.modal = ModalState::None;
                } else if key == "enter" {
                    self.run_confirmed(cx);
                }
                cx.notify();
                return;
            }
            ModalState::RestoreLayouts(layouts) => {
                if key == "escape" {
                    self.modal = ModalState::None;
                } else if key == "enter" {
                    self.restore_layouts(layouts, cx);
                }
                cx.notify();
                return;
            }
            ModalState::Priority(change) => {
                if key == "escape" {
                    self.modal = ModalState::None;
                } else if key == "enter" {
                    self.confirm_priority(&change, cx);
                }
                cx.notify();
                return;
            }
            ModalState::DeleteCommand { id, name } => {
                if key == "escape" {
                    self.modal = ModalState::None;
                } else if key == "enter" {
                    self.delete_command(&id, &name, cx);
                }
                cx.notify();
                return;
            }
            ModalState::ConfirmReset { all } => {
                if key == "escape" {
                    self.modal = ModalState::None;
                } else if key == "enter" {
                    self.confirm_reset(all, cx);
                }
                cx.notify();
                return;
            }
            ModalState::None => {}
        }

        if self.key_edit.is_some() {
            self.handle_key_edit(event, cx);
            return;
        }
        if self.color_edit.is_some() {
            self.handle_color_key(event, cx);
            return;
        }
        if self.customizing() && self.switcher_menu.is_none() {
            self.handle_customize_key(event, cx);
            return;
        }
        if self.group_menu.is_some() {
            self.handle_group_menu_key(key, cx);
            return;
        }
        if self.priority_menu.is_some() {
            self.handle_priority_menu_key(key, cx);
            return;
        }
        if self.part_menu.is_some() || self.bar_menu.is_some() || self.device_menu.is_some() {
            if key == "escape" {
                self.part_menu = None;
                self.bar_menu = None;
                self.device_menu = None;
                cx.notify();
            }
            return;
        }
        if self.switcher_menu.is_some() {
            if key == "escape" {
                self.switcher_menu = None;
                cx.notify();
            }
            return;
        }
        if self.menu.is_some() {
            self.handle_menu_key(key, window, cx);
            return;
        }

        if self.handle_search_key(event, cx) {
            return;
        }
        if self.handle_shortcut(event, window, cx) {
            return;
        }
        if self.view == View::Performance {
            if !control && !alt {
                match key {
                    "up" => self.cycle_resource(-1, cx),
                    "down" => self.cycle_resource(1, cx),
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                        if let Ok(index) = key.parse::<usize>() {
                            self.select_resource_by_index(index.saturating_sub(1), cx);
                        }
                    }
                    "escape" if self.performance().view_all => self.toggle_view_all(cx),
                    _ => {}
                }
            }
            return;
        }
        if self.view == View::Settings {
            self.handle_settings_key(event, cx);
            return;
        }
        if self.view == View::Details {
            match key {
                "down" => self.select_details_row(1, None, cx),
                "up" => self.select_details_row(-1, None, cx),
                "home" => self.select_details_row(0, Some(0), cx),
                "end" => self.select_details_row(0, Some(usize::MAX), cx),
                "pageup" => self.select_details_row(-10, None, cx),
                "pagedown" => self.select_details_row(10, None, cx),
                "enter" => self.toggle_selected_details_heading(cx),
                "left" => self.step_details_row(false, cx),
                "right" => self.step_details_row(true, cx),
                "escape" => {
                    if !self.details_query.is_empty() {
                        self.clear_search(SearchField::Details);
                    }
                    self.set_search_focus(SearchField::Details, false);
                    cx.notify();
                }
                "backspace" if !control && !alt => {
                    if !self.details_query.is_empty()
                        && self.details_query.key("backspace", false, false) == FieldKey::Changed
                    {
                        self.after_search_change(SearchField::Details, true);
                        cx.notify();
                    }
                }
                _ => {
                    if let Some(ch) = typed
                        && control == alt
                    {
                        self.set_search_focus(SearchField::Details, true);
                        self.details_query.insert(ch);
                        self.after_search_change(SearchField::Details, false);
                        cx.notify();
                    }
                }
            }
            return;
        }
        if self.view == View::Services {
            match key {
                "down" => self.select_service_row(1, None, cx),
                "up" => self.select_service_row(-1, None, cx),
                "home" => self.select_service_row(0, Some(0), cx),
                "end" => self.select_service_row(0, Some(usize::MAX), cx),
                "pageup" => self.select_service_row(-10, None, cx),
                "pagedown" => self.select_service_row(10, None, cx),
                "escape" => {
                    if !self.services_query.is_empty() {
                        self.clear_search(SearchField::Services);
                    }
                    self.set_search_focus(SearchField::Services, false);
                    cx.notify();
                }
                "backspace" if !control && !alt => {
                    if !self.services_query.is_empty()
                        && self.services_query.key("backspace", false, false) == FieldKey::Changed
                    {
                        self.after_search_change(SearchField::Services, true);
                        cx.notify();
                    }
                }
                _ => {
                    if let Some(ch) = typed
                        && control == alt
                    {
                        self.set_search_focus(SearchField::Services, true);
                        self.services_query.insert(ch);
                        self.after_search_change(SearchField::Services, false);
                        cx.notify();
                    }
                }
            }
            return;
        }
        if self.view == View::StartupApps {
            match key {
                "down" => self.select_startup_row(1, None, cx),
                "up" => self.select_startup_row(-1, None, cx),
                "home" => self.select_startup_row(0, Some(0), cx),
                "end" => self.select_startup_row(0, Some(usize::MAX), cx),
                "pageup" => self.select_startup_row(-10, None, cx),
                "pagedown" => self.select_startup_row(10, None, cx),
                "escape" => {
                    if !self.startup_query.is_empty() {
                        self.clear_search(SearchField::StartupApps);
                    }
                    self.set_search_focus(SearchField::StartupApps, false);
                    cx.notify();
                }
                "backspace" if !control && !alt => {
                    if !self.startup_query.is_empty()
                        && self.startup_query.key("backspace", false, false) == FieldKey::Changed
                    {
                        self.after_search_change(SearchField::StartupApps, true);
                        cx.notify();
                    }
                }
                _ => {
                    if let Some(ch) = typed
                        && control == alt
                    {
                        self.set_search_focus(SearchField::StartupApps, true);
                        self.startup_query.insert(ch);
                        self.after_search_change(SearchField::StartupApps, false);
                        cx.notify();
                    }
                }
            }
            return;
        }
        if self.view == View::Users {
            match key {
                "down" => self.select_user_row(1, None, cx),
                "up" => self.select_user_row(-1, None, cx),
                "home" => self.select_user_row(0, Some(0), cx),
                "end" => self.select_user_row(0, Some(usize::MAX), cx),
                "pageup" => self.select_user_row(-10, None, cx),
                "pagedown" => self.select_user_row(10, None, cx),
                "enter" => match self.users_selected {
                    Some(UserSelection::Session(sid)) => {
                        self.toggle_user_session_expanded(sid, cx);
                    }
                    Some(UserSelection::Process(key)) => {
                        self.toggle_user_group_expanded(key, cx);
                    }
                    None => {}
                },
                "right" => match self.users_selected {
                    Some(UserSelection::Session(sid)) if self.users_collapsed.remove(&sid) => {
                        cx.notify();
                    }
                    Some(UserSelection::Process(key)) if self.users_expanded_groups.insert(key) => {
                        cx.notify();
                    }
                    _ => {}
                },
                "left" => match self.users_selected {
                    Some(UserSelection::Session(sid)) if self.users_collapsed.insert(sid) => {
                        cx.notify();
                    }
                    Some(UserSelection::Process(key))
                        if self.users_expanded_groups.remove(&key) =>
                    {
                        cx.notify();
                    }
                    _ => {}
                },
                "escape" => {
                    if !self.users_query.is_empty() {
                        self.clear_search(SearchField::Users);
                    }
                    self.set_search_focus(SearchField::Users, false);
                    cx.notify();
                }
                "backspace" if !control && !alt => {
                    if !self.users_query.is_empty()
                        && self.users_query.key("backspace", false, false) == FieldKey::Changed
                    {
                        self.after_search_change(SearchField::Users, true);
                        cx.notify();
                    }
                }
                _ => {
                    if let Some(ch) = typed
                        && control == alt
                    {
                        self.set_search_focus(SearchField::Users, true);
                        self.users_query.insert(ch);
                        self.after_search_change(SearchField::Users, false);
                        cx.notify();
                    }
                }
            }
            return;
        }
        match key {
            "down" => self.select_process_row(1, None, cx),
            "up" => self.select_process_row(-1, None, cx),
            "home" => self.select_process_row(0, Some(0), cx),
            "end" => self.select_process_row(0, Some(usize::MAX), cx),
            "pageup" => self.select_process_row(-10, None, cx),
            "pagedown" => self.select_process_row(10, None, cx),
            "enter" => self.toggle_selected_group(cx),
            "right" => self.step_row(true, cx),
            "left" => self.step_row(false, cx),
            "escape" => {
                if !self.query.is_empty() {
                    self.clear_search(SearchField::Processes);
                }
                self.set_search_focus(SearchField::Processes, false);
                cx.notify();
            }
            "backspace" if !control && !alt => {
                if !self.query.is_empty()
                    && self.query.key("backspace", false, false) == FieldKey::Changed
                {
                    self.after_search_change(SearchField::Processes, true);
                    cx.notify();
                }
            }
            _ => {
                if let Some(ch) = typed
                    && control == alt
                {
                    self.set_search_focus(SearchField::Processes, true);
                    self.query.insert(ch);
                    self.after_search_change(SearchField::Processes, false);
                    cx.notify();
                }
            }
        }
    }
}

impl Render for SpikeApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.window_handle.is_none() {
            self.window_handle = Some(window.window_handle());
        }
        let light = match self.theme_mode {
            ThemeMode::Dark => false,
            ThemeMode::Light => true,
            ThemeMode::System => matches!(
                window.appearance(),
                WindowAppearance::Light | WindowAppearance::VibrantLight
            ),
        };
        set_light_theme(light);
        // Windows can change the theme while someone chooses a color.
        if self
            .color_edit
            .as_ref()
            .is_some_and(|edit| edit.is_light() != light)
        {
            self.finish_color(true, cx);
        }
        set_colors(self.colors.chosen(light));
        set_scroll_bar_mode(self.scroll_bars);
        self.update_logo(window, cx);
        let viewport = window.viewport_size();
        let window_width = viewport.width.as_f32();
        let shape = BarShape::new(self.tab_bar(), window_width);
        self.bar_shape = shape;
        let page_width = shape.page_width(window_width);
        let compact = shape.small_page(window_width);
        let content = &self.layouts.active().content;
        let toolbar = match self.view {
            View::Details => content.visible(Area::DetailsToolbar),
            _ => content.visible(Area::Toolbar),
        };
        let own = toolbar
            .iter()
            .filter(|part| own_command_id(part.id).is_some())
            .map(|part| part.label);
        self.icon_toolbar = icons_only(
            page_width - command_labels_width(own),
            self.switcher == SwitcherPosition::Title,
        );
        self.spots.borrow_mut().clear();
        let available = (page_width - 32.0).max(320.0);
        let preview_room = if self.preview_open {
            self.preview_width + PREVIEW_SPLITTER_WIDTH
        } else {
            0.0
        };
        let table_available = (available - preview_room).max(260.0);
        let chip_room = self.add_chip_room(Zone::Area(Area::Columns));
        let mut widths = column_widths(&self.layouts.active().content, table_available - chip_room);
        if self.preview_open
            && self.layouts.active().content.name_auto_grow
            && let Some((_, width)) = widths.iter_mut().find(|(id, _)| *id == "name")
        {
            *width = width.max(200.0);
        }
        let columns_width: f32 = widths.iter().map(|(_, width)| width).sum();
        let table_width = table_width(columns_width + chip_room, table_available);
        let lead = lead_column(&self.layouts.active().content);
        let collected = self.collected();

        let entity = cx.entity();
        let tree = self.group_by() == GroupBy::StartedBy;
        let row_count = self.rows.len();
        let total_memory = self
            .snapshot
            .as_ref()
            .map(|s| s.system.physical_total_bytes)
            .unwrap_or(0);
        let focus = self.focus.clone();
        let modal_state = self.modal.clone();
        let query_empty = self.query.is_empty();
        let list_scroll = self.list_scroll.clone();
        let menu_open = self.menu.is_some() || self.popup_open();

        let toolbar = render_toolbar(self, cx);

        let mut table_inner = div()
            .flex()
            .flex_col()
            .w(px(table_width))
            .flex_shrink_0()
            .flex_1()
            .min_h(px(0.0))
            .child(render_header(self, &widths, cx));

        if row_count == 0 {
            table_inner = table_inner.child(
                div()
                    .flex()
                    .justify_center()
                    .pt(px(48.0))
                    .text_color(rgb(DIM))
                    .child(if query_empty {
                        "Waiting for process data…"
                    } else {
                        "No processes match your search."
                    }),
            );
        } else {
            table_inner = table_inner.child(
                div().flex().flex_col().flex_1().min_h(px(0.0)).child(
                    uniform_list(
                        "tm-rows",
                        row_count,
                        cx.processor(move |this, range: Range<usize>, _window, cx| {
                            let mut items = Vec::with_capacity(range.len());
                            for index in range {
                                let Some(row) = this.rows.get(index).cloned() else {
                                    continue;
                                };
                                match row.kind {
                                    RowKind::Section { id, title, open } => {
                                        items
                                            .push(render_heading(this, index, id, title, open, cx));
                                    }
                                    RowKind::Process(data) => {
                                        let key = data.process.key;
                                        let group_root = data.group_root;
                                        // In a tree only the arrow opens and closes.
                                        let is_group = data.has_children && !tree;
                                        let selected = this.selected == Some(key);
                                        let left_entity = entity.clone();
                                        let right_entity = entity.clone();
                                        let mut row = div()
                                            .id(("row", index))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .h(px(32.0))
                                            .w_full()
                                            .bg(rgb(if selected { SELECTED_BG } else { TABLE_BG }))
                                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                                left_entity.update(cx, |this, cx| {
                                                    if this.customizing() {
                                                        return;
                                                    }
                                                    this.select_process(key);
                                                    if is_group {
                                                        this.toggle_group(group_root, cx);
                                                    }
                                                    cx.notify();
                                                });
                                            })
                                            .on_mouse_down(MouseButton::Right, {
                                                let right_entity = right_entity.clone();
                                                move |event, _window, cx| {
                                                    right_entity.update(cx, |this, cx| {
                                                        if this.customizing() {
                                                            this.open_editable_menu(
                                                                event.position,
                                                                cx,
                                                            );
                                                            return;
                                                        }
                                                        this.open_menu(
                                                            key,
                                                            event.position.x,
                                                            event.position.y,
                                                            cx,
                                                        );
                                                    });
                                                }
                                            });
                                        if !selected {
                                            row = row.hover(|style| style.bg(rgb(0x26282b)));
                                        }
                                        let context = CellContext {
                                            collected,
                                            total_ram: total_memory,
                                            lead,
                                            selected,
                                            menu_open,
                                            tree: tree.then(|| entity.clone()),
                                        };
                                        for &(id, width) in &widths {
                                            row =
                                                row.child(render_cell(id, &data, width, &context));
                                        }
                                        items.push(row.into_any_element());
                                    }
                                }
                            }
                            items
                        }),
                    )
                    .track_scroll(&list_scroll)
                    .restrict_scroll_to_axis()
                    .size_full(),
                ),
            );
        }

        let table_card = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
            .rounded_md()
            .border_1()
            .border_color(rgb(0x333333))
            .bg(rgb(TABLE_BG))
            .child(table_scroll(
                "table-scroll",
                &self.process_h_scroll,
                (row_count > 0).then_some(&self.list_scroll),
                table_inner,
            ))
            .children(header_add_chip(self, Area::Columns, 48.0, cx));

        let tab_bar = render_tab_bar(self, shape, cx);
        let main_panel: AnyElement = match self.view {
            View::Processes => {
                let mut content_row = div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .p_2()
                    .child(table_card);
                if self.preview_open {
                    content_row = content_row
                        .child(preview_splitter(self, cx))
                        .child(preview_pane(self, cx));
                }
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .child(toolbar)
                    .child(content_row)
                    .into_any_element()
            }
            View::Performance => performance_view(self, compact, cx),
            View::Details => details_view(self, available, cx),
            View::Services => services_view(self, available, cx),
            View::StartupApps => startup_view(self, available, cx),
            View::Users => users_view(self, available, cx),
            View::Settings => settings_view(self, compact, cx),
        };

        let mut root = div()
            .id("tm-root")
            .track_focus(&focus)
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_sm()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_key(event, window, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.apply_resize_drag(event, cx);
                this.apply_preview_resize(event, cx);
            }))
            .capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                this.finish_resize(cx);
                this.finish_preview_resize(cx);
            }))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.followed = None))
            .on_scroll(cx.listener(|this, _, _, _| this.followed = None));
        let page = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .children(switcher_tabs(self, cx))
            .children(customize_bar(self, cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .child(main_panel),
            );
        root = match shape.side {
            Side::Left => root.flex_row().child(tab_bar).child(page),
            Side::Right => root.flex_row().child(page).child(tab_bar),
            Side::Top => root.flex_col().child(tab_bar).child(page),
            Side::Bottom => root.flex_col().child(page).child(tab_bar),
        };
        let (inset_right, inset_bottom) = shape.corner_inset();

        if let Some((ok, notice)) = self.notice.clone() {
            let can_undo = self
                .notice_undo
                .as_ref()
                .is_some_and(|undo| undo.applies_to(&self.layouts));
            let undo_outside =
                self.outside_notice.undo && self.outside.can_undo(&self.layouts, &self.chosen());
            let undo_import = self.outside_notice.import && self.can_undo_import();
            // It may have been approved or deleted in the meantime.
            let review = self.outside_notice.review.clone().filter(|id| {
                let command = self.own_commands.get(id);
                command.is_some_and(|command| command.approval == Approval::Waiting)
            });
            root = root.child(
                div()
                    .id("spike-notice")
                    .absolute()
                    .right(px(16.0 + inset_right))
                    .bottom(px(16.0 + inset_bottom))
                    .max_w(px(440.0))
                    .occlude()
                    .px_4()
                    .py_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(if ok { 0x3d6b4f } else { 0x844545 }))
                    .bg(rgb(0x262626))
                    .text_color(rgb(TEXT))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.notice = None;
                            cx.notify();
                        }),
                    )
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(div().min_w(px(0.0)).child(notice))
                    .children(can_undo.then(|| {
                        div().flex_shrink_0().child(flat_action_button(
                            "notice-undo",
                            "Undo",
                            true,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.undo_quick_hide(cx);
                            }),
                        ))
                    }))
                    .children(review.map(|id| {
                        div().flex_shrink_0().child(flat_action_button(
                            "notice-review",
                            "Look at it",
                            true,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.review_command(&id, cx);
                            }),
                        ))
                    }))
                    .children(undo_import.then(|| {
                        div().flex_shrink_0().child(flat_action_button(
                            "notice-undo-import",
                            "Undo",
                            true,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.undo_import(cx);
                            }),
                        ))
                    }))
                    .children(undo_outside.then(|| {
                        div().flex_shrink_0().child(flat_action_button(
                            "notice-undo-outside",
                            "Undo",
                            true,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.undo_outside(cx);
                            }),
                        ))
                    })),
            );
        }

        root = root
            .children(update_message(self, (inset_right, inset_bottom), cx))
            .children(process_menu(self, viewport, cx))
            .children(render_switcher_menu(self, viewport, cx))
            .children(bar_menu(self, viewport, cx))
            .children(device_menu(self, viewport, cx))
            .children(group_menu(self, viewport, cx))
            .children(priority_menu(self, viewport, cx))
            .children(customize_popups(self, viewport, cx));

        match modal_state {
            ModalState::Center(center) => {
                root = root.children(command_center(self, &center, viewport, cx));
            }
            ModalState::Share(dialog) => {
                let card = share_view(&dialog, viewport.height.as_f32() - 24.0, cx);
                // A stray click must not throw away what was picked.
                root = root.children(modal_layer(card, false, cx));
            }
            ModalState::Command(draft) => {
                let room = viewport.height.as_f32() - 24.0;
                let card = command_dialog(&draft, room, cx);
                // A stray click must not throw away what was typed.
                root = root.children(modal_layer(card, false, cx));
            }
            ModalState::RunOwn(ready) => {
                let card = run_dialog(&ready, cx);
                root = root.children(modal_layer(card, true, cx));
            }
            ModalState::RestoreLayouts(layouts) => {
                let card = restore_dialog(&layouts, cx);
                root = root.children(modal_layer(card, true, cx));
            }
            ModalState::Priority(change) => {
                let card = priority_dialog(self, &change, cx);
                root = root.children(modal_layer(card, true, cx));
            }
            ModalState::DeleteCommand { id, name } => {
                let card = delete_dialog(&id, &name, cx);
                root = root.children(modal_layer(card, true, cx));
            }
            ModalState::ConfirmReset { all } => {
                let backdrop = div()
                    .id("tm-reset-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(rgb(0x000000))
                    .opacity(0.55)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.modal = ModalState::None;
                            cx.notify();
                        }),
                    );
                let card = reset_dialog(all, &self.layouts.active().name, cx);
                root = root.child(backdrop).child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card),
                );
            }
            ModalState::EndTask { prompt, targets } => {
                let backdrop = div()
                    .id("spike-modal-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(rgb(0x000000))
                    .opacity(0.55)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.modal = ModalState::None;
                            cx.notify();
                        }),
                    );
                let card = div()
                    .id("spike-modal-card")
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .w(px(430.0))
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0x3a3a3a))
                    .bg(rgb(0x2b2b2b))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("End task"),
                    )
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .child(format!("End {}? Unsaved data may be lost.", prompt.heading)),
                    )
                    .children(end_task_list(&prompt.items))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(menu_button(
                                "spike-cancel",
                                "Cancel",
                                cx.listener(|this, _, _, cx| {
                                    this.modal = ModalState::None;
                                    cx.notify();
                                }),
                            ))
                            .child(accent_button(
                                "spike-confirm",
                                "End task",
                                cx.listener(move |this, _, _, cx| {
                                    this.send_command(
                                        AppCommand::EndTask {
                                            targets: targets.clone(),
                                        },
                                        cx,
                                    );
                                }),
                            )),
                    );
                root = root.child(backdrop).child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card),
                );
            }
            ModalState::RunTask { admin } => {
                let backdrop = div()
                    .id("tm-run-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(rgb(0x000000))
                    .opacity(0.55)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.modal = ModalState::None;
                            this.run_query.clear();
                            cx.notify();
                        }),
                    );
                let input_text = if self.run_query.is_empty() {
                    "Type the name of a program, folder, document, or resource".to_string()
                } else {
                    format!("{}|", self.run_query)
                };
                let input_text_color = if self.run_query.is_empty() { DIM } else { TEXT };
                let can_run = !self.run_query.trim().is_empty();
                let card = div()
                    .id("tm-run-card")
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w(px(RUN_DIALOG_W))
                    .h(px(RUN_DIALOG_H))
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0x3a3a3a))
                    .bg(rgb(0x2b2b2b))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Run new task"),
                    )
                    .child(div().text_color(rgb(MUTED)).child("Open:"))
                    .child(
                        div()
                            .id("tm-run-input")
                            .flex()
                            .items_center()
                            .h(px(34.0))
                            .px_3()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(0x4c7fb8))
                            .bg(rgb(0x202020))
                            .text_color(rgb(input_text_color))
                            .truncate()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    window.focus(&this.focus, cx);
                                    cx.notify();
                                }),
                            )
                            .child(input_text),
                    )
                    .child(
                        div()
                            .id("tm-run-admin")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    if let ModalState::RunTask { admin } = &mut this.modal {
                                        *admin = !*admin;
                                    }
                                    window.focus(&this.focus, cx);
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(16.0))
                                    .h(px(16.0))
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(if admin { ACCENT_LINE } else { 0x6a6a6a }))
                                    .bg(rgb(if admin { 0x2f6fb0 } else { 0x202020 }))
                                    .text_xs()
                                    .text_color(rgb(ON_ACCENT))
                                    .child(if admin { "✓" } else { "" }),
                            )
                            .child(
                                div()
                                    .text_color(rgb(if admin { TEXT } else { MUTED }))
                                    .child("Create this task with administrative privileges"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .mt_auto()
                            .child(menu_button(
                                "tm-run-cancel",
                                "Cancel",
                                cx.listener(|this, _, window, cx| {
                                    this.modal = ModalState::None;
                                    this.run_query.clear();
                                    window.focus(&this.focus, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(if can_run {
                                accent_button(
                                    "tm-run-ok",
                                    "OK",
                                    cx.listener(|this, _, _, cx| this.submit_run_task(cx)),
                                )
                                .into_any_element()
                            } else {
                                div()
                                    .id("tm-run-ok-disabled")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(30.0))
                                    .px_4()
                                    .rounded_md()
                                    .bg(rgb(0x2c4f72))
                                    .text_color(rgb(0x8d9aa8))
                                    .child("OK")
                                    .into_any_element()
                            }),
                    );
                root = root.child(backdrop).child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card),
                );
            }
            ModalState::Details { process } => {
                let process = (*process).clone();
                let rows = details_rows(&process, collected);
                let details_text = process_details(&process, collected);
                let backdrop = div()
                    .id("tm-details-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(rgb(0x000000))
                    .opacity(0.55)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.modal = ModalState::None;
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }),
                    );
                let mut rows_el = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden();
                for (label, value) in rows {
                    let is_path = label == "Path";
                    let mut row = div().flex().flex_row().gap_3().w_full();
                    row = if is_path {
                        row.items_start().py_1()
                    } else {
                        row.items_center().h(px(26.0))
                    };
                    rows_el = rows_el.child(
                        row.child(
                            div()
                                .w(px(132.0))
                                .flex_shrink_0()
                                .text_color(rgb(MUTED))
                                .child(label.to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_color(rgb(TEXT))
                                .child(value),
                        ),
                    );
                }
                let card = div()
                    .id("tm-details-card")
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w(px(DETAILS_DIALOG_W))
                    .h(px(DETAILS_DIALOG_H))
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0x3a3a3a))
                    .bg(rgb(0x2b2b2b))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Details"),
                    )
                    .child(rows_el)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(menu_button(
                                "tm-details-copy",
                                "Copy details",
                                cx.listener(move |this, _, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        details_text.clone(),
                                    ));
                                    this.modal = ModalState::None;
                                    window.focus(&this.focus, cx);
                                    this.show_notice(
                                        true,
                                        "Process details copied to the clipboard.",
                                        cx,
                                    );
                                }),
                            ))
                            .child(accent_button(
                                "tm-details-close",
                                "Close",
                                cx.listener(|this, _, window, cx| {
                                    this.modal = ModalState::None;
                                    window.focus(&this.focus, cx);
                                    cx.notify();
                                }),
                            )),
                    );
                root = root.child(backdrop).child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card),
                );
            }
            ModalState::ConfirmService {
                name,
                display_name,
                action,
            } => {
                let label = if display_name.is_empty() {
                    name.clone()
                } else {
                    display_name.clone()
                };
                let verb = match action {
                    ServiceAction::Start => "Start",
                    ServiceAction::Stop => "Stop",
                    ServiceAction::Restart => "Restart",
                };
                let backdrop = div()
                    .id("tm-service-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(rgb(0x000000))
                    .opacity(0.55)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.modal = ModalState::None;
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }),
                    );
                let card = div()
                    .id("tm-service-card")
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .w(px(440.0))
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0x3a3a3a))
                    .bg(rgb(0x2b2b2b))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(format!("{verb} service")),
                    )
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .child(format!(
                                "{verb} {label}? Windows will apply service dependencies and may stop dependent services."
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(menu_button(
                                "tm-service-cancel",
                                "Cancel",
                                cx.listener(|this, _, window, cx| {
                                    this.modal = ModalState::None;
                                    window.focus(&this.focus, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(accent_button(
                                "tm-service-confirm",
                                verb,
                                cx.listener(move |this, _, _, cx| {
                                    this.send_command(
                                        AppCommand::ControlService {
                                            name: name.clone(),
                                            display_name: display_name.clone(),
                                            action,
                                        },
                                        cx,
                                    );
                                }),
                            )),
                    );
                root = root.child(backdrop).child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card),
                );
            }
            ModalState::ConfirmUserSession {
                session_id,
                user_name,
                is_current,
                action,
            } => {
                let (title, verb, body) = match action {
                    UserSessionAction::Disconnect => (
                        "Disconnect user",
                        "Disconnect",
                        if is_current {
                            format!(
                                "Disconnect {user_name} (Session {session_id})? This is your current session: Windows will lock the screen and return to sign-in without closing your apps."
                            )
                        } else {
                            format!(
                                "Disconnect {user_name} (Session {session_id})? Their apps will keep running in the background."
                            )
                        },
                    ),
                    UserSessionAction::SignOut => (
                        "Sign out user",
                        "Sign out",
                        if is_current {
                            format!(
                                "Sign out {user_name} (Session {session_id})? This is your current session: all open apps will close and any unsaved work will be lost."
                            )
                        } else {
                            format!(
                                "Sign out {user_name} (Session {session_id})? All apps in that session will close and any unsaved work will be lost."
                            )
                        },
                    ),
                };
                let backdrop = div()
                    .id("tm-user-session-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(rgb(0x000000))
                    .opacity(0.55)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.modal = ModalState::None;
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }),
                    );
                let card = div()
                    .id("tm-user-session-card")
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .w(px(460.0))
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0x3a3a3a))
                    .bg(rgb(0x2b2b2b))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(title),
                    )
                    .child(div().text_color(rgb(MUTED)).child(body))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(menu_button(
                                "tm-user-session-cancel",
                                "Cancel",
                                cx.listener(|this, _, window, cx| {
                                    this.modal = ModalState::None;
                                    window.focus(&this.focus, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(accent_button(
                                "tm-user-session-confirm",
                                verb,
                                cx.listener(move |this, _, _, cx| {
                                    this.send_command(
                                        AppCommand::ControlUserSession {
                                            session_id,
                                            user_name: user_name.clone(),
                                            action,
                                        },
                                        cx,
                                    );
                                }),
                            )),
                    );
                root = root.child(backdrop).child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card),
                );
            }
            ModalState::NetworkActivation => {
                let backdrop = div()
                    .id("tm-network-activation-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(rgb(0x000000))
                    .opacity(0.55)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.modal = ModalState::None;
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }),
                    );
                let card = div()
                    .id("tm-network-activation-card")
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .w(px(560.0))
                    .p_5()
                    .border_1()
                    .border_color(rgb(0x3a3a3a))
                    .bg(rgb(0x2b2b2b))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Turn on network use per app"),
                    )
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .child("Windows only shows this to administrators, so Oxet sets up a small helper that does it. You approve it once. After that it stays on until you turn it off, also when you open Oxet again."),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(DIM))
                            .child("The helper only counts how many bytes each app sends and receives. It runs only while Oxet shows network use, and you can remove it in Settings."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(flat_action_button(
                                "tm-activate-cancel",
                                "Cancel",
                                true,
                                cx.listener(|this, _, window, cx| {
                                    this.modal = ModalState::None;
                                    window.focus(&this.focus, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(accent_button(
                                "tm-activate-admin",
                                "Turn on",
                                cx.listener(|this, _, window, cx| {
                                    this.set_up_network(window, cx);
                                }),
                            )),
                    );
                root = root.child(backdrop).child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card),
                );
            }
            ModalState::ToggleTaskManager { enable } => {
                let backdrop = div()
                    .id("tm-replace-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(rgb(0x000000))
                    .opacity(0.55)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.modal = ModalState::None;
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }),
                    );
                let title = if enable {
                    "Replace Windows Task Manager"
                } else {
                    "Restore Windows Task Manager"
                };
                let body = if enable {
                    "Requires administrator approval once. Windows will open Oxet when taskmgr.exe is launched, including Ctrl+Shift+Esc. The secure Ctrl+Alt+Del screen remains controlled by Windows. Oxet refuses to overwrite another debugger."
                } else {
                    "Requires administrator approval once. This removes only Oxet's redirect and restores the normal Windows Task Manager."
                };
                let confirm_label = if enable { "Replace" } else { "Restore" };
                let card = div()
                    .id("tm-replace-card")
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .w(px(500.0))
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0x3a3a3a))
                    .bg(rgb(0x2b2b2b))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(title),
                    )
                    .child(div().text_color(rgb(MUTED)).child(body))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(menu_button(
                                "tm-replace-cancel",
                                "Cancel",
                                cx.listener(|this, _, window, cx| {
                                    this.modal = ModalState::None;
                                    window.focus(&this.focus, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(accent_button(
                                "tm-replace-confirm",
                                confirm_label,
                                cx.listener(move |this, _, _, cx| {
                                    this.send_command(
                                        AppCommand::SetTaskManagerReplacement { enabled: enable },
                                        cx,
                                    );
                                }),
                            )),
                    );
                root = root.child(backdrop).child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card),
                );
            }
            ModalState::None => {}
        }

        root
    }
}

/// Darkens the page and centers a dialog on it.
fn modal_layer(
    card: AnyElement,
    click_closes: bool,
    cx: &mut Context<SpikeApp>,
) -> [AnyElement; 2] {
    let cover = || div().absolute().top_0().left_0().size_full();
    let backdrop = cover()
        .id("modal-backdrop")
        .occlude()
        .bg(rgb(0x000000))
        .opacity(0.55)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                if click_closes {
                    this.modal = ModalState::None;
                    cx.notify();
                }
            }),
        );
    let center = cover().flex().items_center().justify_center().child(card);
    [backdrop.into_any_element(), center.into_any_element()]
}

fn flat_button(
    id: &'static str,
    label: &'static str,
    active: bool,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.0))
        .px_3()
        .border_1()
        .border_color(rgb(if active { 0x3f6f9f } else { 0x343434 }))
        .bg(rgb(if active { 0x223247 } else { 0x1f1f1f }))
        .text_color(rgb(if active { 0xdbeafe } else { MUTED }))
        .text_sm()
        .cursor_pointer()
        .aria_label(label)
        .hover(|s| s.bg(rgb(0x262b31)))
        .on_mouse_down(MouseButton::Left, handler)
        .child(label.to_string())
        .into_any_element()
}

fn paint_canvas_rect(
    window: &mut Window,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    color: gpui::Rgba,
) {
    window.paint_quad(gpui::quad(
        Bounds::new(point(px(left), px(top)), size(px(width), px(height))),
        px(0.0),
        color,
        px(0.0),
        gpui::transparent_black(),
        Default::default(),
    ));
}

fn nice_ceiling(value: f64) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        return 1.0;
    }
    let exponent = value.log10().floor();
    let base = 10f64.powf(exponent);
    let fraction = value / base;
    let nice = if fraction <= 1.0 {
        1.0
    } else if fraction <= 2.0 {
        2.0
    } else if fraction <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * base
}

fn graph_label(unit: GraphUnit, value: f64) -> String {
    match unit {
        GraphUnit::Percent => format!("{value:.0}%"),
        GraphUnit::Bytes => format_bytes(value.max(0.0) as u64),
        GraphUnit::BytesPerSecond => format_bytes_per_sec(value),
        GraphUnit::BitsPerSecond => format_rate_short(value),
    }
}

fn line_graph(
    series: &[f64],
    accent: u32,
    height: f32,
    grid: bool,
    labels: bool,
    unit: GraphUnit,
    floor_max: f64,
) -> AnyElement {
    let max_value = series.iter().copied().fold(0.0_f64, f64::max);
    let scale = match unit {
        GraphUnit::Percent => 100.0,
        _ => nice_ceiling(max_value.max(floor_max)),
    };
    scaled_line_graph(series, accent, height, grid, labels, unit, scale)
}

fn scaled_line_graph(
    series: &[f64],
    accent: u32,
    height: f32,
    grid: bool,
    labels: bool,
    unit: GraphUnit,
    scale: f64,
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
    let accent_color = rgb(accent);
    let fill_color = rgba((accent << 8) | 0x28);
    let grid_color = rgb(0x252525);
    let baseline_color = rgb(0x303030);
    let mut wrapper = div()
        .relative()
        .w_full()
        .h(px(height))
        .bg(rgb(0x151515))
        .overflow_hidden();
    wrapper = wrapper.child(
        canvas(
            move |_, _, _| {},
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
    wrapper.into_any_element()
}

fn compare_text(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
}

fn compare_option_text(a: &Option<String>, b: &Option<String>) -> std::cmp::Ordering {
    compare_text(a.as_deref().unwrap_or(""), b.as_deref().unwrap_or(""))
}

fn compare_f32(a: f32, b: f32) -> std::cmp::Ordering {
    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
}

fn format_cpu_time(ticks_100ns: u64) -> String {
    let total_seconds = ticks_100ns / 10_000_000;
    let days = total_seconds / 86_400;
    let hours = (total_seconds % 86_400) / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;
    if days > 0 {
        format!("{days}:{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{hours}:{minutes:02}:{seconds:02}")
    }
}

fn flat_action_button(
    id: impl Into<gpui::ElementId>,
    label: &str,
    enabled: bool,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut button = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.0))
        .px_3()
        .border_1()
        .border_color(rgb(0x343434))
        .bg(rgb(0x1f1f1f))
        .text_sm()
        .text_color(rgb(if enabled { TEXT } else { 0x6f6f6f }))
        .aria_label(label.to_string())
        .child(label.to_string());
    if enabled {
        button = button
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0x262b31)))
            .on_mouse_down(MouseButton::Left, handler);
    }
    button.into_any_element()
}

fn detail_cell(text: String, width: f32, align_right: bool, color: u32) -> AnyElement {
    detail_cell_indented(text, width, align_right, color, 8.0)
}

fn detail_cell_indented(
    text: String,
    width: f32,
    align_right: bool,
    color: u32,
    left_pad: f32,
) -> AnyElement {
    let mut cell = div()
        .flex()
        .items_center()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .pl(px(left_pad))
        .pr_2()
        .truncate()
        .text_color(rgb(color))
        .child(text);
    if align_right {
        cell = cell.justify_end();
    }
    cell.into_any_element()
}

/// Show which setting was looked up. The background goes a little past the
/// text, which stays where it is.
fn light_up(part: gpui::Div, found: bool) -> gpui::Div {
    if found {
        part.mx(px(-12.0)).px(px(12.0)).bg(rgb(FOUND_BG))
    } else {
        part
    }
}

fn settings_row(title: &str, description: &str, control: AnyElement) -> AnyElement {
    let found = found_marker(title);
    light_up(div().relative(), found.is_some())
        .children(found)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_6()
        .py_4()
        .border_b_1()
        .border_color(rgb(0x2a2a2a))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(DIM))
                        .child(description.to_string()),
                ),
        )
        .child(div().flex_shrink_0().child(control))
        .into_any_element()
}

fn settings_section(title: &str, rows: Vec<AnyElement>) -> AnyElement {
    let found = found_marker(title);
    let section = light_up(div().relative().flex().flex_col(), found.is_some());
    let mut section = section.children(found).child(
        div()
            .pt_2()
            .text_xs()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(MUTED))
            .child(title.to_ascii_uppercase()),
    );
    for row in rows {
        section = section.child(row);
    }
    section.into_any_element()
}

fn settings_view(app: &SpikeApp, compact: bool, cx: &mut Context<SpikeApp>) -> AnyElement {
    set_found_setting(app.found_setting.clone());
    let integration = app
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.system.integration.clone())
        .unwrap_or_default();

    let mut theme_buttons = div().flex().flex_row().gap_1();
    for (label, mode, id) in [
        ("Dark", ThemeMode::Dark, "settings-theme-dark"),
        ("Light", ThemeMode::Light, "settings-theme-light"),
        ("System", ThemeMode::System, "settings-theme-system"),
    ] {
        theme_buttons = theme_buttons.child(flat_button(
            id,
            label,
            app.theme_mode == mode,
            cx.listener(move |this, _, _, cx| this.set_theme_mode(mode, cx)),
        ));
    }

    let mut scroll_bar_buttons = div().flex().flex_row().gap_1();
    for mode in ScrollBarMode::ALL {
        scroll_bar_buttons = scroll_bar_buttons.child(flat_button(
            mode.label(),
            mode.label(),
            app.scroll_bars == mode,
            cx.listener(move |this, _, _, cx| this.set_scroll_bars(mode, cx)),
        ));
    }

    let mut refresh_buttons = div().flex().flex_row().gap_1();
    for (label, ms, id) in [
        ("1s", 1000u64, "settings-refresh-1"),
        ("2s", 2000u64, "settings-refresh-2"),
        ("5s", 5000u64, "settings-refresh-5"),
    ] {
        refresh_buttons = refresh_buttons.child(flat_button(
            id,
            label,
            app.refresh_ms == ms,
            cx.listener(move |this, _, _, cx| this.set_refresh_ms(ms, cx)),
        ));
    }

    let (tm_active, tm_conflict) = match &integration.task_manager {
        TaskManagerIntegration::Active => (true, None),
        TaskManagerIntegration::Stale => (false, None),
        TaskManagerIntegration::Conflict(value) => (false, Some(value.clone())),
        TaskManagerIntegration::Off => (false, None),
    };
    let tm_description = match &integration.task_manager {
        TaskManagerIntegration::Off => {
            "Turn on to open Oxet when Windows taskmgr.exe is launched, including Ctrl+Shift+Esc. Requires UAC once; only redirects taskmgr.exe, not the secure Ctrl+Alt+Del screen."
        }
        TaskManagerIntegration::Active => {
            "Oxet is the taskmgr.exe replacement. Turn off to restore Windows Task Manager."
        }
        TaskManagerIntegration::Stale => {
            "The redirect points to an older Oxet path. Turn it on to repair it to this executable."
        }
        TaskManagerIntegration::Conflict(_) => {
            "Another debugger is configured for taskmgr.exe. Oxet will not overwrite or remove it."
        }
    };
    let tm_control: AnyElement = if let Some(conflict) = tm_conflict {
        div()
            .flex()
            .items_center()
            .max_w(px(300.0))
            .h(px(28.0))
            .px_3()
            .border_1()
            .border_color(rgb(0x844545))
            .text_color(rgb(MUTED))
            .truncate()
            .child(format!("Conflict: {conflict}"))
            .into_any_element()
    } else {
        flat_action_button(
            "settings-task-manager-toggle",
            if tm_active { "On" } else { "Off" },
            true,
            cx.listener(move |this, _, window, cx| {
                this.modal = ModalState::ToggleTaskManager { enable: !tm_active };
                window.focus(&this.focus, cx);
                cx.notify();
            }),
        )
    };

    let mut history_buttons = div().flex().flex_row().gap_1();
    for (label, minutes, id) in [
        ("1m", 1u32, "settings-history-1"),
        ("2m", 2u32, "settings-history-2"),
        ("5m", 5u32, "settings-history-5"),
        ("10m", 10u32, "settings-history-10"),
    ] {
        history_buttons = history_buttons.child(flat_button(
            id,
            label,
            app.history_minutes == minutes,
            cx.listener(move |this, _, _, cx| this.set_history_minutes(minutes, cx)),
        ));
    }
    let history_description = if app.process_history_needed() && !app.process_history.is_empty() {
        format!(
            "How many minutes of RAM, CPU, disk, network, and GPU history to keep per process for graphs and export. Recording {} processes ({}).",
            app.process_history.process_count(),
            format_bytes(app.process_history.memory_bytes() as u64)
        )
    } else {
        "How many minutes of RAM, CPU, disk, network, and GPU history to keep per process for graphs and export. Nothing is recorded when no feature needs it (0 B used).".to_string()
    };

    let behavior = vec![
        settings_row(
            "Refresh interval",
            "How often Oxet samples processes, services, and devices.",
            refresh_buttons.into_any_element(),
        ),
        settings_row(
            "Process history",
            &history_description,
            history_buttons.into_any_element(),
        ),
        settings_row(
            "Confirm before ending tasks",
            "Show a confirmation dialog before ending a process or process tree.",
            flat_button(
                "settings-confirm-end",
                if app.confirm_end_task { "On" } else { "Off" },
                app.confirm_end_task,
                cx.listener(|this, _, _, cx| {
                    let next = !this.confirm_end_task;
                    this.set_confirm_end_task(next, cx);
                }),
            ),
        ),
        settings_row(
            "Restore last page and window",
            "Reopen on the last view you used with the saved window position and size.",
            flat_button(
                "settings-restore-page",
                if app.restore_last_page { "On" } else { "Off" },
                app.restore_last_page,
                cx.listener(|this, _, _, cx| {
                    let next = !this.restore_last_page;
                    this.set_restore_last_page(next, cx);
                }),
            ),
        ),
    ];

    let layouts = layouts_settings(app, cx);

    let content = div()
        .id("settings-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .track_scroll(&app.part_scrolls.settings)
        .overflow_y_scroll()
        .px(px(if compact { 16.0 } else { 24.0 }))
        .py_4()
        .gap_4()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                // A click elsewhere is an answer too.
                let found = this.found_setting.take().is_some();
                if this.key_edit.take().is_some() || found {
                    cx.notify();
                }
                this.finish_color(true, cx);
            }),
        )
        .child(settings_section(
            "Appearance",
            vec![
                settings_row(
                    "Theme",
                    "Choose a dark palette, a light palette, or follow the Windows app theme.",
                    theme_buttons.into_any_element(),
                ),
                settings_row(
                    "Scroll bars",
                    "Automatic ones are thin until you point at them.",
                    scroll_bar_buttons.into_any_element(),
                ),
            ],
        ))
        .child(settings_section("Colors", color_settings(app, cx)))
        .child(settings_section("Layouts", layouts))
        .child(settings_section(
            "Hidden parts",
            hidden_parts_settings(app, cx),
        ))
        .child(settings_section(
            "Your commands",
            commands_settings(app, cx),
        ))
        .child(settings_section(
            "Keyboard shortcuts",
            keyboard_settings(app, cx),
        ))
        .child(settings_section("Files and AI tools", outside_settings(app, cx)))
        .child(settings_section(
            "Permanent priorities",
            priority_settings(app, cx),
        ))
        .child(settings_section(
            "Integration",
            network_settings(app, cx)
                .into_iter()
                .chain([settings_row(
                    "Replace Windows Task Manager",
                    tm_description,
                    tm_control,
                )])
                .collect(),
        ))
        .child(settings_section("Behavior", behavior))
        .child(settings_section("Updates", update_settings(app, cx)))
        .child(settings_section(
            "About",
            vec![
                settings_row(
                    "Oxet Task Manager",
                    "Native GPUI interface and Win32 collectors. No webview, browser engine, or embedded JavaScript runtime.",
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(format!("Version {}", env!("CARGO_PKG_VERSION")))
                        .into_any_element(),
                ),
                settings_row(
                    "Resource target",
                    "Private working set stays under 50 MB at idle. Nothing keeps running after exit; the helpers, if on, stop within 10 seconds, except while a program is set to Realtime permanently.",
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("No telemetry")
                        .into_any_element(),
                ),
            ],
        ));

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(64.0))
        .px(px(if compact { 16.0 } else { 20.0 }))
        .flex_shrink_0()
        .bg(rgb(0x202020))
        .border_b_1()
        .border_color(rgb(0x2a2a2a))
        .child(page_title("Settings", title_switcher(app, cx)))
        .children(
            app.shortcut_label(KeyAction::Settings)
                .map(|keys| div().text_xs().text_color(rgb(DIM)).child(keys)),
        );

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .child(header)
        .child(scroll_bars(
            "settings-bar",
            content,
            Some(&app.part_scrolls.settings),
            None,
        ))
        .into_any_element()
}

fn toolbar_button(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    enabled: bool,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mut el = div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(30.0))
        .px_3()
        .rounded_md()
        .text_color(rgb(if enabled { TEXT } else { 0x6f6f6f }))
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if enabled {
                handler(event, window, cx);
            }
        })
        .child(div().font_family("Segoe Fluent Icons").child(icon))
        .child(label);
    if enabled {
        el = el.cursor_pointer().hover(|s| s.bg(rgb(0x303030)));
    }
    el
}

fn menu_button(
    id: &'static str,
    label: &'static str,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(30.0))
        .px_4()
        .rounded_md()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x303030))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(MENU_LIT)))
        .on_mouse_down(MouseButton::Left, handler)
        .child(label)
}

fn accent_button(
    id: &'static str,
    label: &'static str,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(30.0))
        .px_4()
        .bg(rgb(0x2f6fb0))
        .text_color(rgb(ON_ACCENT))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x3b7dc0)))
        .on_mouse_down(MouseButton::Left, handler)
        .child(label)
}

fn blend_hex(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |shift: u32| {
        let ca = ((a >> shift) & 0xFF) as f32;
        let cb = ((b >> shift) & 0xFF) as f32;
        (ca + (cb - ca) * t) as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

fn format_ram(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| "—".to_string(), format_bytes)
}

/// Everything an end-task confirmation covers, scrolling after eight rows.
fn end_task_list(items: &[String]) -> Option<AnyElement> {
    if items.is_empty() {
        return None;
    }
    let mut list = div()
        .id("tm-end-list")
        .flex()
        .flex_col()
        .max_h(px(8.0 * 22.0))
        .overflow_y_scroll()
        .px_2()
        .rounded_md()
        .bg(rgb(0x1f1f1f));
    for item in items {
        list = list.child(
            div()
                .h(px(22.0))
                .flex_shrink_0()
                .truncate()
                .text_sm()
                .child(item.clone()),
        );
    }
    Some(scroll_area("end-list-bar", Axis::Vertical, list).into_any_element())
}

/// Whether the search on Details shows a process. `query` is in lower case.
fn process_matches(process: &ProcessSnapshot, query: &str) -> bool {
    query.is_empty()
        || process.name.to_ascii_lowercase().contains(query)
        || process.key.pid.to_string().contains(query)
        || process
            .details
            .user_name
            .as_deref()
            .is_some_and(|value| value.to_ascii_lowercase().contains(query))
        || process
            .executable_path
            .as_deref()
            .is_some_and(|value| value.to_ascii_lowercase().contains(query))
        || process
            .details
            .command_line
            .as_deref()
            .is_some_and(|value| value.to_ascii_lowercase().contains(query))
}

/// Whether the search on Services shows a service.
fn service_matches(service: &ServiceSnapshot, query: &str) -> bool {
    query.is_empty()
        || service.name.to_ascii_lowercase().contains(query)
        || service.display_name.to_ascii_lowercase().contains(query)
        || service.description.to_ascii_lowercase().contains(query)
        || service.group.to_ascii_lowercase().contains(query)
        || service.state.label().to_ascii_lowercase().contains(query)
        || service
            .pid
            .is_some_and(|pid| pid.to_string().contains(query))
}

/// The selected process, unless the search hides it: nothing may act on a row
/// that is not on screen.
fn listed_process<'a>(
    processes: &'a [ProcessSnapshot],
    selected: ProcessKey,
    query: &str,
) -> Option<&'a ProcessSnapshot> {
    processes
        .iter()
        .find(|process| process.key == selected && process_matches(process, query))
}

/// The same for a service.
fn listed_service<'a>(
    services: &'a [ServiceSnapshot],
    selected: &str,
    query: &str,
) -> Option<&'a ServiceSnapshot> {
    services
        .iter()
        .find(|service| service.name == selected && service_matches(service, query))
}

/// Whether the search on Startup apps shows an app.
fn startup_matches(item: &StartupAppSnapshot, query: &str) -> bool {
    query.is_empty()
        || item.name.to_ascii_lowercase().contains(query)
        || item.publisher.to_ascii_lowercase().contains(query)
        || item.status.label().to_ascii_lowercase().contains(query)
        || item
            .target
            .source
            .label()
            .to_ascii_lowercase()
            .contains(query)
        || item.command.to_ascii_lowercase().contains(query)
}

/// The selected startup app, unless the search hides it.
fn listed_startup_app<'a>(
    apps: &'a [StartupAppSnapshot],
    selected: &StartupTarget,
    query: &str,
) -> Option<&'a StartupAppSnapshot> {
    apps.iter()
        .find(|item| &item.target == selected && startup_matches(item, query))
}

fn user_session_matches(session: &UserSessionSnapshot, query: &str) -> bool {
    query.is_empty()
        || session.user_name.to_ascii_lowercase().contains(query)
        || session.domain.to_ascii_lowercase().contains(query)
        || session.client_name.to_ascii_lowercase().contains(query)
        || session.state.label().to_ascii_lowercase().contains(query)
        || session.session_id.to_string().contains(query)
}

/// `value`, unless the data behind it was not collected.
fn if_collected(collected: DataNeeds, need: DataNeeds, value: String) -> String {
    if collected.contains(need) {
        value
    } else {
        "Not collected in this layout".to_string()
    }
}

fn process_details(process: &ProcessSnapshot, collected: DataNeeds) -> String {
    let details = &process.details;
    let or_dash = |value: &Option<String>| value.clone().unwrap_or_else(|| "—".to_string());
    let detail = |value: String| if_collected(collected, DataNeeds::DETAILS, value);
    let status = if process.efficiency_mode {
        "Efficiency mode"
    } else {
        "Normal"
    };
    let lines = [
        ("Publisher", or_dash(&process.publisher)),
        ("Status", status.to_string()),
        ("User", detail(or_dash(&details.user_name))),
        ("Architecture", detail(or_dash(&details.architecture))),
        (
            "Priority",
            detail(or_dash(
                &details
                    .priority
                    .map(|priority| priority.label().to_string()),
            )),
        ),
        ("CPU", format!("{}%", format_percent(process.cpu_percent))),
        ("CPU time", format_cpu_time(details.cpu_time_100ns)),
        (
            "Private working set",
            if_collected(
                collected,
                DataNeeds::PRIVATE_RAM,
                format_ram(process.private_working_set_bytes),
            ),
        ),
        ("Working set (total)", format_ram(process.working_set_bytes)),
        ("Private commit", format_bytes(process.private_bytes)),
        ("Paged pool", format_bytes(details.paged_pool_bytes)),
        ("NP pool", format_bytes(details.nonpaged_pool_bytes)),
        ("Threads", detail(details.thread_count.to_string())),
        ("Handles", detail(details.handle_count.to_string())),
        ("Disk", format_disk_rate(process.disk_bytes_per_sec)),
        (
            "Network",
            if_collected(
                collected,
                DataNeeds::PROCESS_NETWORK,
                format_network_rate(process.network_megabits_per_sec),
            ),
        ),
        (
            "GPU",
            if_collected(
                collected,
                DataNeeds::GPU,
                format_gpu_percent(process.gpu_percent),
            ),
        ),
        ("Started", format_started_time(process.key.start_time_100ns)),
        ("Path", or_dash(&process.executable_path)),
        (
            "Command line",
            if_collected(
                collected,
                DataNeeds::COMMAND_LINE,
                or_dash(&details.command_line),
            ),
        ),
    ];
    let mut text = format!("{} (PID {})", process.name, process.key.pid);
    for (label, value) in lines {
        text.push_str(&format!("\n{label}: {value}"));
    }
    text
}

fn format_started_time(start_time_100ns: u64) -> String {
    if start_time_100ns == 0 {
        return "—".to_string();
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        let file_time = FILETIME {
            dwLowDateTime: (start_time_100ns & 0xFFFF_FFFF) as u32,
            dwHighDateTime: (start_time_100ns >> 32) as u32,
        };
        let mut utc = SYSTEMTIME::default();
        let mut local = SYSTEMTIME::default();
        let converted = unsafe {
            FileTimeToSystemTime(&file_time, &mut utc).is_ok()
                && SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok()
        };
        if converted {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond
            );
        }
    }
    "—".to_string()
}

fn details_rows(process: &ProcessSnapshot, collected: DataNeeds) -> Vec<(&'static str, String)> {
    vec![
        ("Name", process.name.clone()),
        ("PID", process.key.pid.to_string()),
        (
            "Publisher",
            process.publisher.clone().unwrap_or_else(|| "—".to_string()),
        ),
        (
            "Status",
            if process.efficiency_mode {
                "Efficiency mode".to_string()
            } else {
                "Normal".to_string()
            },
        ),
        ("CPU", format!("{}%", format_percent(process.cpu_percent))),
        (
            "RAM (private)",
            if_collected(
                collected,
                DataNeeds::PRIVATE_RAM,
                format_ram(process.private_working_set_bytes),
            ),
        ),
        ("Working set (total)", format_ram(process.working_set_bytes)),
        ("Private commit", format_bytes(process.private_bytes)),
        ("Disk", format_disk_rate(process.disk_bytes_per_sec)),
        (
            "Network",
            if_collected(
                collected,
                DataNeeds::PROCESS_NETWORK,
                format_network_rate(process.network_megabits_per_sec),
            ),
        ),
        (
            "GPU",
            if_collected(
                collected,
                DataNeeds::GPU,
                format_gpu_percent(process.gpu_percent),
            ),
        ),
        ("Started", format_started_time(process.key.start_time_100ns)),
        (
            "Path",
            process
                .executable_path
                .clone()
                .unwrap_or_else(|| "—".to_string()),
        ),
    ]
}

#[cfg(windows)]
fn load_icon(path: Option<&str>) -> Option<Arc<RenderImage>> {
    use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGetFileInfoW};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, IDI_APPLICATION, LoadIconW};
    use windows::core::PCWSTR;

    unsafe {
        match path {
            Some(path) => {
                let mut info = SHFILEINFOW::default();
                let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
                let result = SHGetFileInfoW(
                    PCWSTR(wide.as_ptr()),
                    Default::default(),
                    Some(&mut info),
                    size_of::<SHFILEINFOW>() as u32,
                    SHGFI_ICON | SHGFI_SMALLICON,
                );
                if result == 0 || info.hIcon.0.is_null() {
                    return None;
                }
                let image = hicon_to_image(info.hIcon);
                let _ = DestroyIcon(info.hIcon);
                image
            }
            None => {
                let icon = LoadIconW(None, IDI_APPLICATION).ok()?;
                hicon_to_image(icon)
            }
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn hicon_to_image(
    hicon: windows::Win32::UI::WindowsAndMessaging::HICON,
) -> Option<Arc<RenderImage>> {
    use windows::Win32::Graphics::Gdi::{
        BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        GetDIBits, GetObjectW, HGDIOBJ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    let mut icon_info = ICONINFO::default();
    GetIconInfo(hicon, &mut icon_info).ok()?;
    let color_bitmap = icon_info.hbmColor;
    let mask_bitmap = icon_info.hbmMask;
    if color_bitmap.0.is_null() && mask_bitmap.0.is_null() {
        return None;
    }
    let hbm = if !color_bitmap.0.is_null() {
        color_bitmap
    } else {
        mask_bitmap
    };
    let mut bitmap = BITMAP::default();
    let got = GetObjectW(
        HGDIOBJ(hbm.0),
        size_of::<BITMAP>() as i32,
        Some((&mut bitmap as *mut BITMAP).cast()),
    );
    if got == 0 || bitmap.bmWidth <= 0 || bitmap.bmHeight <= 0 {
        cleanup_icon_bitmaps(color_bitmap, mask_bitmap);
        return None;
    }
    let width = bitmap.bmWidth;
    let height = bitmap.bmHeight;
    let hdc = CreateCompatibleDC(None);
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
    let lines = GetDIBits(
        hdc,
        hbm,
        0,
        height as u32,
        Some(pixels.as_mut_ptr().cast()),
        &mut info,
        DIB_RGB_COLORS,
    );
    let _ = DeleteDC(hdc);
    cleanup_icon_bitmaps(color_bitmap, mask_bitmap);
    if lines == 0 {
        return None;
    }
    // GetDIBits returns BGRA, which is the channel order GPUI's RenderImage
    // expects. Do not swap to RGBA here or red and blue will be inverted.
    let has_alpha = pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0);
    if !has_alpha {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            if pixel[0] == 0 && pixel[1] == 0 && pixel[2] == 0 {
                pixel[3] = 0;
            } else {
                pixel[3] = 255;
            }
        }
    }
    let buffer = image::RgbaImage::from_raw(width as u32, height as u32, pixels)?;
    let frame = image::Frame::new(buffer);
    Some(Arc::new(RenderImage::new(vec![frame])))
}

#[cfg(windows)]
#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn cleanup_icon_bitmaps(
    color: windows::Win32::Graphics::Gdi::HBITMAP,
    mask: windows::Win32::Graphics::Gdi::HBITMAP,
) {
    use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
    if !color.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(color.0));
    }
    if !mask.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(mask.0));
    }
}

#[cfg(not(windows))]
fn load_icon(_path: Option<&str>) -> Option<Arc<RenderImage>> {
    None
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn current_window_rect(maximized: bool) -> Option<SavedWindow> {
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowPlacement, WINDOWPLACEMENT,
    };
    use windows::core::PCWSTR;

    let title = wide_string(WINDOW_TITLE);
    unsafe {
        let hwnd = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())).ok()?;
        if hwnd.0.is_null() {
            return None;
        }
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let _ = GetWindowPlacement(hwnd, &mut placement);
        let rect = placement.rcNormalPosition;
        Some(SavedWindow {
            x: rect.left as f32,
            y: rect.top as f32,
            width: (rect.right - rect.left) as f32,
            height: (rect.bottom - rect.top) as f32,
            maximized,
        })
    }
}

#[cfg(not(windows))]
fn current_window_rect(_maximized: bool) -> Option<SavedWindow> {
    None
}

#[cfg(windows)]
fn restore_window_placement(saved: SavedWindow) {
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, HWND_TOP, SW_MAXIMIZE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SetForegroundWindow, SetWindowPos, ShowWindow,
    };
    use windows::core::PCWSTR;

    let title = wide_string(WINDOW_TITLE);
    let mut shown = false;
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(50));
        let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) }) else {
            continue;
        };
        if hwnd.0.is_null() {
            continue;
        }
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                saved.x.round() as i32,
                saved.y.round() as i32,
                saved.width.round().max(840.0) as i32,
                saved.height.round().max(580.0) as i32,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            // An elevated helper is launched with SW_HIDE. Windows applies
            // that startup show state to the first ShowWindow call, so call
            // ShowWindow once to consume it before showing or maximizing.
            let _ = ShowWindow(hwnd, SW_SHOW);
            if saved.maximized {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let _ = SetForegroundWindow(hwnd);
        }
        shown = true;
        break;
    }
    if !shown
        && let Ok(hwnd) = unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) }
        && !hwnd.0.is_null()
    {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }
}

#[cfg(not(windows))]
#[cfg(windows)]
fn restore_window_placement(saved: SavedWindow) {
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_SHOW, SW_SHOWMAXIMIZED, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
        ShowWindow,
    };
    use windows::core::PCWSTR;

    let title: Vec<u16> = WINDOW_TITLE
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while std::time::Instant::now() < deadline {
        // SAFETY: `title` is a NUL-terminated wide string valid for the call.
        if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) } {
            if !hwnd.0.is_null() {
                // SAFETY: hwnd is a live top-level window owned by this app.
                // Move the outer window rect to the saved monitor before it is
                // shown, so multi-monitor placement is not clamped to primary.
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        saved.x.round() as i32,
                        saved.y.round() as i32,
                        saved.width.round() as i32,
                        saved.height.round() as i32,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    if saved.maximized {
                        let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
                    } else {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                }
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(not(windows))]
fn restore_window_placement(_saved: SavedWindow) {}

/// What the saved layout shows, so the first samples already skip the rest.
pub fn initial_needs() -> DataNeeds {
    let preferences = UiPrefs::load();
    let layouts = LayoutStore::new(LayoutStore::default_dir())
        .load(
            &preferences.layout_order,
            &preferences.active_layout,
            &preferences.legacy_table(),
            &preferences.shared_settings(),
        )
        .set;
    wanted_data(
        layouts.active().content.needs(),
        // Whether Windows allows it is only known after the first sample.
        network_wanted(preferences.network_use, NetworkAccess::NeedsSetup),
    )
}

pub fn run(
    snapshots: Receiver<Snapshot>,
    commands: Sender<AppCommand>,
    results: Receiver<ActionResult>,
    refresh_interval: Arc<AtomicU64>,
    data_needs: Arc<AtomicU32>,
) {
    let preferences = UiPrefs::load();
    refresh_interval.store(preferences.refresh_ms, Ordering::Relaxed);
    let interval_for_app = refresh_interval.clone();
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let window_bounds = match &preferences.window {
                Some(saved)
                    if saved.width >= 840.0
                        && saved.height >= 580.0
                        && saved.x >= -saved.width + 100.0
                        && saved.y >= 0.0
                        && saved.x < 10_000.0
                        && saved.y < 10_000.0 =>
                {
                    let restore = Bounds::new(
                        point(px(saved.x), px(saved.y)),
                        size(px(saved.width), px(saved.height)),
                    );
                    if saved.maximized {
                        WindowBounds::Maximized(restore)
                    } else {
                        WindowBounds::Windowed(restore)
                    }
                }
                _ => WindowBounds::centered(None, size(px(1320.0), px(840.0)), cx),
            };
            let initial_preferences = preferences.clone();
            let has_saved_window = preferences.window.is_some();
            let restore_saved = preferences.window.clone();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(window_bounds),
                    titlebar: Some(TitlebarOptions {
                        title: Some(WINDOW_TITLE.into()),
                        ..Default::default()
                    }),
                    window_min_size: Some(size(px(840.0), px(580.0))),
                    // Restored windows are placed explicitly on their saved
                    // monitor before being shown.
                    show: !has_saved_window,
                    ..Default::default()
                },
                move |window, cx| {
                    let snapshots = snapshots.clone();
                    let commands = commands.clone();
                    let results = results.clone();
                    let prefs = initial_preferences.clone();
                    let interval = interval_for_app.clone();
                    let needs = data_needs.clone();
                    let app = cx.new(|cx| {
                        SpikeApp::new(snapshots, commands, results, prefs, interval, needs, cx)
                    });
                    app.update(cx, |this, cx| {
                        // Without this, no key works until the first click.
                        window.focus(&this.focus, cx);
                        this.bounds_subscription =
                            Some(cx.observe_window_bounds(window, |this, window, cx| {
                                this.capture_window_bounds(window, cx);
                                cx.notify();
                            }));
                        this.appearance_subscription =
                            Some(cx.observe_window_appearance(window, |_, _, cx| cx.notify()));
                    });
                    app
                },
            )
            .detach_and_log_err(cx);
            if let Some(saved) = restore_saved {
                std::thread::spawn(move || restore_window_placement(saved));
            }
            cx.activate(true);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_hidden_by_the_search_is_never_acted_on() {
        let mut process = process_table::tests::process(7, 1);
        process.name = "notepad.exe".to_string();
        let key = process.key;
        let processes = [process];
        assert!(listed_process(&processes, key, "").is_some());
        assert!(listed_process(&processes, key, "notepad").is_some());
        assert!(listed_process(&processes, key, "chrome").is_none());
        let services = [ServiceSnapshot {
            name: "Spooler".to_string(),
            display_name: "Print Spooler".to_string(),
            description: "Prints".to_string(),
            group: String::new(),
            pid: None,
            state: tm_core::ServiceState::Stopped,
            accepts_stop: false,
            accepts_pause: false,
        }];
        assert!(listed_service(&services, "Spooler", "print").is_some());
        assert!(listed_service(&services, "Spooler", "defender").is_none());
    }

    #[test]
    fn old_settings_files_still_load() {
        let text = r#"{
            "window": null, "sort_column": 4, "sort_descending": false,
            "widths": [420.0, 124.0, 170.0, 76.0, 140.0, 88.0, 88.0, 66.0],
            "name_auto_grow": true, "view": 1, "theme": "light", "refresh_ms": 2000
        }"#;
        let preferences: UiPrefs = serde_json::from_str(text).unwrap();
        assert_eq!(preferences.theme, "light");
        assert_eq!(preferences.active_layout, "full");
        assert!(preferences.layout_order.is_empty());
        assert_eq!(preferences.switcher, "sidebar");
        assert_eq!(preferences.widths[4], 140.0);
        assert!(preferences.closed_headings.is_empty());
    }

    #[test]
    fn changes_from_outside_are_off_until_someone_turns_them_on() {
        let fresh = UiPrefs::default();
        assert!(!fresh.load_outside);
        // Also after an update from a version that did not have them.
        let old: UiPrefs = serde_json::from_str("{}").unwrap();
        assert!(!old.load_outside);
    }

    #[test]
    fn copied_details_say_when_something_was_not_collected() {
        let process = ProcessSnapshot {
            key: ProcessKey {
                pid: 7,
                start_time_100ns: 1,
            },
            name: "tool.exe".to_string(),
            description: None,
            parent_pid: 0,
            session_id: 1,
            executable_path: None,
            is_windows_image: false,
            has_window: false,
            app_id: None,
            publisher: None,
            efficiency_mode: false,
            cpu_percent: 0.0,
            working_set_bytes: Some(2048),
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
        };
        let skipped = process_details(&process, DataNeeds::NONE);
        for field in [
            "GPU",
            "Network",
            "Threads",
            "Handles",
            "User",
            "Private working set",
            "Command line",
        ] {
            let line = format!("{field}: Not collected in this layout");
            assert!(skipped.contains(&line), "{field}\n{skipped}");
        }
        assert!(
            skipped.contains("Working set (total): 2.00 KiB"),
            "{skipped}"
        );
        let collected = process_details(&process, DataNeeds::ALL);
        assert!(!collected.contains("Not collected"), "{collected}");
    }

    #[test]
    fn a_failed_settings_save_keeps_the_last_version() {
        let dir = std::env::temp_dir().join(format!("oxet-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("ui-state.json");
        let mut preferences = UiPrefs::default();
        preferences.save_to(&path).unwrap();
        let first = std::fs::read_to_string(&path).unwrap();
        // The new version cannot be written where it goes first.
        std::fs::create_dir(dir.join("ui-state.json.tmp")).unwrap();
        preferences.theme = "light".to_string();
        assert!(preferences.save_to(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), first);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn details_columns_match_the_parts_catalog() {
        let parts: Vec<_> = tm_core::catalog()
            .iter()
            .filter(|part| part.area == tm_core::Area::DetailsColumns)
            .collect();
        assert_eq!(parts.len(), DetailsColumn::ALL.len());
        for (part, column) in parts.into_iter().zip(DetailsColumn::ALL) {
            assert_eq!(part.id, column.part_id());
        }
    }

    #[test]
    fn the_old_details_sorting_moves_into_layouts() {
        let preferences = UiPrefs {
            details_sort_column: DetailsColumn::Threads.index(),
            details_sort_descending: true,
            ..UiPrefs::default()
        };
        let sort = preferences.shared_settings().details_sort;
        assert_eq!((sort.column.as_str(), sort.descending), ("threads", true));
    }

    #[test]
    fn the_scroll_bar_choice_is_saved_and_older_files_still_load() {
        let old: UiPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(
            ScrollBarMode::from_pref(&old.scroll_bars),
            ScrollBarMode::Automatic
        );
        let wide = UiPrefs {
            scroll_bars: ScrollBarMode::Wide.pref_value().to_string(),
            ..UiPrefs::default()
        };
        let text = serde_json::to_string(&wide).unwrap();
        let read: UiPrefs = serde_json::from_str(&text).unwrap();
        assert_eq!(
            ScrollBarMode::from_pref(&read.sanitized().scroll_bars),
            ScrollBarMode::Wide
        );
    }
}
