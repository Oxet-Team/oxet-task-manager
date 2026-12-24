//! GPUI presentation layer for Oxet Task Manager.

mod layout_store;
mod theme;

use std::collections::{HashMap, HashSet, VecDeque};
use std::mem::size_of;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use flume::{Receiver, Sender};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, ClipboardItem, Context, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    ObjectFit, ParentElement, PathBuilder, Pixels, QuitMode, Render, RenderImage, ScrollHandle,
    ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, StyledImage, Subscription,
    TaskExt, TitlebarOptions, UniformList, UniformListScrollHandle, Window, WindowAppearance,
    WindowBounds, WindowOptions, canvas, div, img, point, px, size, uniform_list,
};
use gpui_platform::application;
use layout_store::{LayoutStore, LegacyTable, SwitcherPosition};
use serde::{Deserialize, Serialize};
use theme::{rgb, rgba, set_light_theme};
use tm_core::{
    ActionResult, AppCommand, DiskDeviceSnapshot, EndPrompt, GpuDeviceSnapshot, LayoutSet,
    NetworkAccess, NetworkDeviceSnapshot, ProcessCategory, ProcessKey, ProcessSnapshot,
    ProcessSort, ProcessSortColumn, ProcessTarget, ServiceAction, ServiceSnapshot, ServiceState,
    Snapshot, SortDirection, SystemSnapshot, TaskManagerIntegration, build_process_groups,
    end_task_prompt, filter_processes, format_bytes, format_disk_rate, format_gpu_percent,
    format_network_rate, format_percent, format_percent_header,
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

const COLUMN_COUNT: usize = 8;
const COLUMN_MIN: [f32; COLUMN_COUNT] = [100.0, 96.0, 120.0, 68.0, 76.0, 76.0, 76.0, 60.0];
const COLUMN_DEFAULT: [f32; COLUMN_COUNT] = [420.0, 124.0, 170.0, 76.0, 88.0, 88.0, 88.0, 66.0];
const RUN_DIALOG_W: f32 = 470.0;
const RUN_DIALOG_H: f32 = 238.0;
const DETAILS_DIALOG_W: f32 = 620.0;
const DETAILS_DIALOG_H: f32 = 552.0;
const NOTICE_DURATION: Duration = Duration::from_secs(4);
const HISTORY_LEN: usize = 60;
const SIDEBAR_WIDTH: f32 = 196.0;
const SIDEBAR_COMPACT_WIDTH: f32 = 58.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Processes,
    Performance,
    Details,
    Services,
    Settings,
}

impl View {
    fn pref_value(self) -> usize {
        match self {
            View::Processes => 0,
            View::Performance => 1,
            View::Details => 2,
            View::Services => 3,
            View::Settings => 4,
        }
    }

    fn from_pref(value: usize) -> Option<Self> {
        match value {
            0 => Some(View::Processes),
            1 => Some(View::Performance),
            2 => Some(View::Details),
            3 => Some(View::Services),
            4 => Some(View::Settings),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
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

    fn index(self) -> usize {
        self as usize
    }

    fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    fn label(self) -> &'static str {
        match self {
            DetailsColumn::Name => "Name",
            DetailsColumn::Pid => "PID",
            DetailsColumn::Status => "Status",
            DetailsColumn::User => "User name",
            DetailsColumn::Cpu => "CPU",
            DetailsColumn::Memory => "Memory",
            DetailsColumn::Commit => "Commit size",
            DetailsColumn::PagedPool => "Paged pool",
            DetailsColumn::NonpagedPool => "NP pool",
            DetailsColumn::Priority => "Priority",
            DetailsColumn::CpuTime => "CPU time",
            DetailsColumn::Threads => "Threads",
            DetailsColumn::Handles => "Handles",
            DetailsColumn::Platform => "Platform",
            DetailsColumn::Architecture => "Architecture",
            DetailsColumn::StartTime => "Start time",
            DetailsColumn::Path => "Path",
            DetailsColumn::CommandLine => "Command line",
        }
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
}

impl ResourceHistories {
    fn new() -> Self {
        Self {
            cpu: zero_series(),
            cpu_cores: Vec::new(),
            memory: zero_series(),
            disks: HashMap::new(),
            networks: HashMap::new(),
            gpus: HashMap::new(),
        }
    }

    fn push(series: &mut VecDeque<f64>, value: f64) {
        if series.len() >= HISTORY_LEN {
            series.pop_front();
        }
        series.push_back(value);
    }

    fn record(&mut self, system: &SystemSnapshot) {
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

fn build_resource_items(system: &SystemSnapshot, show_all_adapters: bool) -> Vec<ResourceItem> {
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
        title: "Memory".to_string(),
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
        if !show_all_adapters && network.is_extra {
            continue;
        }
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Name = 0,
    Status = 1,
    Publisher = 2,
    Cpu = 3,
    Memory = 4,
    Disk = 5,
    Network = 6,
    Gpu = 7,
}

impl Column {
    const ALL: [Column; COLUMN_COUNT] = [
        Column::Name,
        Column::Status,
        Column::Publisher,
        Column::Cpu,
        Column::Memory,
        Column::Disk,
        Column::Network,
        Column::Gpu,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    fn from_sort_column(column: ProcessSortColumn) -> Self {
        match column {
            ProcessSortColumn::Name => Column::Name,
            ProcessSortColumn::Status => Column::Status,
            ProcessSortColumn::Publisher => Column::Publisher,
            ProcessSortColumn::CpuPercent => Column::Cpu,
            ProcessSortColumn::Ram => Column::Memory,
            ProcessSortColumn::Disk => Column::Disk,
            ProcessSortColumn::Network => Column::Network,
            ProcessSortColumn::Gpu => Column::Gpu,
            _ => Column::Name,
        }
    }

    fn sort_column(self) -> ProcessSortColumn {
        match self {
            Column::Name => ProcessSortColumn::Name,
            Column::Status => ProcessSortColumn::Status,
            Column::Publisher => ProcessSortColumn::Publisher,
            Column::Cpu => ProcessSortColumn::CpuPercent,
            Column::Memory => ProcessSortColumn::Ram,
            Column::Disk => ProcessSortColumn::Disk,
            Column::Network => ProcessSortColumn::Network,
            Column::Gpu => ProcessSortColumn::Gpu,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Status => "Status",
            Column::Publisher => "Publisher",
            Column::Cpu => "CPU",
            Column::Memory => "Memory",
            Column::Disk => "Disk",
            Column::Network => "Network",
            Column::Gpu => "GPU",
        }
    }

    fn is_metric(self) -> bool {
        matches!(
            self,
            Column::Cpu | Column::Memory | Column::Disk | Column::Network | Column::Gpu
        )
    }
}

#[derive(Clone)]
struct FlatProcess {
    process: ProcessSnapshot,
    group_root: ProcessKey,
    group_size: usize,
    is_root: bool,
    has_children: bool,
    expanded: bool,
    targets: Vec<ProcessTarget>,
    icon: Option<Arc<RenderImage>>,
}

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
enum RowKind {
    Section(String),
    Process(FlatProcess),
}

#[derive(Clone)]
struct FlatRow {
    kind: RowKind,
}

impl FlatRow {
    fn process_key(&self) -> Option<ProcessKey> {
        match &self.kind {
            RowKind::Section(_) => None,
            RowKind::Process(p) => Some(p.process.key),
        }
    }

    fn process(&self) -> Option<&FlatProcess> {
        match &self.kind {
            RowKind::Section(_) => None,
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
    widths: [f32; COLUMN_COUNT],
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
    #[serde(default = "default_true")]
    confirm_end_task: bool,
    #[serde(default = "default_true")]
    restore_last_page: bool,
    #[serde(default = "default_refresh_ms")]
    refresh_ms: u64,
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
}

fn default_active_layout() -> String {
    "full".to_string()
}

fn default_switcher() -> String {
    SwitcherPosition::default().pref_value().to_string()
}

fn default_theme() -> String {
    "dark".to_string()
}

fn default_refresh_ms() -> u64 {
    1000
}

fn default_perf_resource() -> String {
    "cpu".to_string()
}

fn default_sort_column() -> usize {
    Column::Cpu.index()
}

fn default_widths() -> [f32; COLUMN_COUNT] {
    COLUMN_DEFAULT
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
            widths: COLUMN_DEFAULT,
            name_auto_grow: true,
            view: 0,
            perf_resource: default_perf_resource(),
            perf_view_all: false,
            show_all_adapters: false,
            theme: default_theme(),
            confirm_end_task: true,
            restore_last_page: true,
            refresh_ms: default_refresh_ms(),
            details_sort_column: 0,
            details_sort_descending: false,
            active_layout: default_active_layout(),
            layout_order: Vec::new(),
            switcher: default_switcher(),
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
        for (index, width) in self.widths.iter_mut().enumerate() {
            if !width.is_finite() {
                self.widths = COLUMN_DEFAULT;
                break;
            }
            *width = width.clamp(COLUMN_MIN[index], 1400.0);
        }
        if self.sort_column >= COLUMN_COUNT {
            self.sort_column = default_sort_column();
        }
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

    fn save(&self) {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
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

    fn sort(&self) -> ProcessSort {
        let column = Column::from_index(self.sort_column)
            .map(Column::sort_column)
            .unwrap_or(ProcessSortColumn::CpuPercent);
        let direction = if self.sort_descending {
            SortDirection::Descending
        } else {
            SortDirection::Ascending
        };
        ProcessSort { column, direction }
    }
}

#[derive(Clone)]
struct MenuState {
    x: Pixels,
    y: Pixels,
    group_root: ProcessKey,
    has_children: bool,
    expanded: bool,
    targets: Vec<ProcessTarget>,
    tree_targets: Vec<ProcessTarget>,
    process: ProcessSnapshot,
    display_name: String,
    path: Option<String>,
    efficiency_enabled: bool,
    details: String,
}

#[derive(Clone)]
enum ModalState {
    None,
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
    NetworkActivation,
    ToggleTaskManager {
        enable: bool,
    },
}

#[derive(Clone, Copy)]
struct ResizeDrag {
    column: usize,
    start_x: Pixels,
    start_width: f32,
}

struct SpikeApp {
    snapshot: Option<Snapshot>,
    processes: Vec<ProcessSnapshot>,
    sort: ProcessSort,
    rows: Vec<FlatRow>,
    expanded: HashSet<ProcessKey>,
    selected: Option<ProcessKey>,
    commands: Sender<AppCommand>,
    menu: Option<MenuState>,
    modal: ModalState,
    view: View,
    selected_resource: ResourceKey,
    perf_view_all: bool,
    show_all_adapters: bool,
    history: ResourceHistories,
    notice: Option<(bool, String)>,
    notice_seq: u64,
    window_handle: Option<AnyWindowHandle>,
    query: String,
    query_focused: bool,
    run_query: String,
    paused: bool,
    focus: FocusHandle,
    list_scroll: UniformListScrollHandle,
    details_scroll: UniformListScrollHandle,
    services_scroll: UniformListScrollHandle,
    process_h_scroll: ScrollHandle,
    details_h_scroll: ScrollHandle,
    services_h_scroll: ScrollHandle,
    widths: [f32; COLUMN_COUNT],
    name_auto_grow: bool,
    resizing: Option<ResizeDrag>,
    icons: HashMap<Option<String>, Option<Arc<RenderImage>>>,
    preferences: UiPrefs,
    prefs_seq: u64,
    bounds_subscription: Option<Subscription>,
    appearance_subscription: Option<Subscription>,
    theme_mode: ThemeMode,
    confirm_end_task: bool,
    restore_last_page: bool,
    refresh_ms: u64,
    refresh_interval: Arc<AtomicU64>,
    details_query: String,
    details_query_focused: bool,
    details_selected: Option<ProcessKey>,
    details_sort_column: DetailsColumn,
    details_sort_descending: bool,
    services_query: String,
    services_query_focused: bool,
    services_selected: Option<String>,
    layouts: LayoutSet,
    layout_store: LayoutStore,
    switcher: SwitcherPosition,
    /// The last save failed and the user has been told.
    save_failed: bool,
}

impl SpikeApp {
    fn new(
        snapshots: Receiver<Snapshot>,
        commands: Sender<AppCommand>,
        results: Receiver<ActionResult>,
        preferences: UiPrefs,
        refresh_interval: Arc<AtomicU64>,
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
                            this.apply_snapshot(snapshot);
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

        let sort = preferences.sort();
        let widths = preferences.widths;
        let name_auto_grow = preferences.name_auto_grow;
        let view = if preferences.restore_last_page {
            View::from_pref(preferences.view).unwrap_or(View::Processes)
        } else {
            View::Processes
        };
        let selected_resource = ResourceKey::from_pref(&preferences.perf_resource);
        let perf_view_all = preferences.perf_view_all;
        let show_all_adapters = preferences.show_all_adapters;
        let theme_mode = ThemeMode::from_pref(&preferences.theme);
        let confirm_end_task = preferences.confirm_end_task;
        let restore_last_page = preferences.restore_last_page;
        let refresh_ms = preferences.refresh_ms;
        let details_sort_column = DetailsColumn::from_index(preferences.details_sort_column)
            .unwrap_or(DetailsColumn::Name);
        let details_sort_descending = preferences.details_sort_descending;
        refresh_interval.store(refresh_ms, Ordering::Relaxed);
        let mut layout_store = LayoutStore::new(LayoutStore::default_dir());
        let loaded = layout_store.load(
            &preferences.layout_order,
            &preferences.active_layout,
            &preferences.legacy_table(),
        );
        let switcher = SwitcherPosition::from_pref(&preferences.switcher);
        let this_later = cx.weak_entity();
        cx.on_app_quit(|this, _| {
            // Changes made just before closing are still waiting for the timer.
            let _ = this.save_now();
            async {}
        })
        .detach();
        if !loaded.damaged.is_empty() {
            let message = format!(
                "Could not read these layouts, so they were skipped: {}",
                loaded.damaged.join(", ")
            );
            cx.defer(move |cx| {
                let _ = this_later.update(cx, |this: &mut Self, cx| {
                    this.show_notice(false, &message, cx)
                });
            });
        }
        Self {
            snapshot: None,
            processes: Vec::new(),
            sort,
            rows: Vec::new(),
            expanded: HashSet::new(),
            selected: None,
            commands,
            menu: None,
            modal: ModalState::None,
            view,
            selected_resource,
            perf_view_all,
            show_all_adapters,
            history: ResourceHistories::new(),
            notice: None,
            notice_seq: 0,
            window_handle: None,
            query: String::new(),
            query_focused: false,
            run_query: String::new(),
            paused: false,
            focus: cx.focus_handle(),
            list_scroll: UniformListScrollHandle::new(),
            details_scroll: UniformListScrollHandle::new(),
            services_scroll: UniformListScrollHandle::new(),
            process_h_scroll: ScrollHandle::new(),
            details_h_scroll: ScrollHandle::new(),
            services_h_scroll: ScrollHandle::new(),
            widths,
            name_auto_grow,
            resizing: None,
            icons: HashMap::new(),
            preferences,
            prefs_seq: 0,
            bounds_subscription: None,
            appearance_subscription: None,
            theme_mode,
            confirm_end_task,
            restore_last_page,
            refresh_ms,
            refresh_interval,
            details_query: String::new(),
            details_query_focused: false,
            details_selected: None,
            details_sort_column,
            details_sort_descending,
            services_query: String::new(),
            services_query_focused: false,
            services_selected: None,
            layouts: loaded.set,
            layout_store,
            switcher,
            save_failed: false,
        }
    }

    fn show_notice(&mut self, ok: bool, message: &str, cx: &mut Context<Self>) {
        self.notice_seq = self.notice_seq.wrapping_add(1);
        let seq = self.notice_seq;
        self.notice = Some((ok, message.to_string()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_DURATION).await;
            let _ = this.update(cx, |this, cx| {
                if this.notice_seq == seq {
                    this.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn current_preferences(&self) -> UiPrefs {
        let mut preferences = self.preferences.clone();
        preferences.sort_column = Column::from_sort_column(self.sort.column).index();
        preferences.sort_descending = self.sort.direction == SortDirection::Descending;
        preferences.widths = self.widths;
        preferences.name_auto_grow = self.name_auto_grow;
        preferences.view = self.view.pref_value();
        preferences.perf_resource = self.selected_resource.pref_value();
        preferences.perf_view_all = self.perf_view_all;
        preferences.show_all_adapters = self.show_all_adapters;
        preferences.theme = self.theme_mode.pref_value().to_string();
        preferences.confirm_end_task = self.confirm_end_task;
        preferences.restore_last_page = self.restore_last_page;
        preferences.refresh_ms = self.refresh_ms;
        preferences.details_sort_column = self.details_sort_column.index();
        preferences.details_sort_descending = self.details_sort_descending;
        preferences.active_layout = self.layouts.active().id.clone();
        preferences.layout_order = self
            .layouts
            .layouts()
            .iter()
            .map(|layout| layout.id.clone())
            .collect();
        preferences.switcher = self.switcher.pref_value().to_string();
        preferences
    }

    fn visible_resources(&self) -> Vec<ResourceItem> {
        self.snapshot
            .as_ref()
            .map(|snapshot| build_resource_items(&snapshot.system, self.show_all_adapters))
            .unwrap_or_default()
    }

    fn select_resource(&mut self, key: ResourceKey, cx: &mut Context<Self>) {
        if self.selected_resource != key || self.perf_view_all {
            self.selected_resource = key;
            self.perf_view_all = false;
            self.persist_preferences(cx);
            cx.notify();
        }
    }

    fn set_perf_view_all(&mut self, view_all: bool, cx: &mut Context<Self>) {
        if self.perf_view_all != view_all {
            self.perf_view_all = view_all;
            self.persist_preferences(cx);
            cx.notify();
        }
    }

    fn set_show_all_adapters(&mut self, show_all: bool, cx: &mut Context<Self>) {
        if self.show_all_adapters != show_all {
            self.show_all_adapters = show_all;
            let items = self.visible_resources();
            if !items.iter().any(|item| item.key == self.selected_resource) {
                self.selected_resource = ResourceKey::Cpu;
            }
            self.persist_preferences(cx);
            cx.notify();
        }
    }

    fn cycle_resource(&mut self, delta: isize, cx: &mut Context<Self>) {
        let items = self.visible_resources();
        if items.is_empty() {
            return;
        }
        let len = items.len() as isize;
        let current = items
            .iter()
            .position(|item| item.key == self.selected_resource)
            .unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(len) as usize;
        self.select_resource(items[next].key.clone(), cx);
    }

    fn select_resource_by_index(&mut self, index: usize, cx: &mut Context<Self>) {
        let items = self.visible_resources();
        if let Some(item) = items.get(index) {
            self.select_resource(item.key.clone(), cx);
        }
    }

    fn set_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        if self.view != view {
            self.view = view;
            self.menu = None;
            self.modal = ModalState::None;
            self.query_focused = false;
            self.details_query_focused = false;
            self.services_query_focused = false;
            self.persist_preferences(cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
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

    /// Write settings and layouts without waiting for the timer.
    fn save_now(&mut self) -> std::io::Result<()> {
        self.preferences = self.current_preferences();
        self.preferences.save();
        self.layout_store.save(&self.layouts, true)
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
        self.history.record(&snapshot.system);
        self.processes.clear();
        self.processes.extend(snapshot.processes.iter().cloned());
        self.snapshot = Some(snapshot);
        self.rebuild_rows();
    }

    fn rebuild_rows(&mut self) {
        let searching = !self.query.trim().is_empty();
        let matching: HashSet<ProcessKey> = filter_processes(&self.processes, &self.query)
            .iter()
            .map(|process| process.key)
            .collect();
        let groups = build_process_groups(&self.processes, self.sort);
        let mut rows = Vec::new();
        for category in ProcessCategory::ALL {
            let mut category_rows = Vec::new();
            let mut group_count = 0usize;
            for group in groups.iter().filter(|g| g.category == category) {
                if searching
                    && !group
                        .members
                        .iter()
                        .any(|member| matching.contains(&member.key))
                {
                    continue;
                }
                group_count += 1;
                let has_children = group.members.len() > 1;
                let expanded = has_children && (searching || self.expanded.contains(&group.root));
                let targets: Vec<ProcessTarget> = group
                    .members
                    .iter()
                    .map(|member| ProcessTarget {
                        key: member.key,
                        name: member.name.clone(),
                        efficiency_mode: member.efficiency_mode,
                    })
                    .collect();
                let icon = self.resolve_icon(group.aggregate.executable_path.as_deref());
                category_rows.push(FlatRow {
                    kind: RowKind::Process(FlatProcess {
                        process: group.aggregate.clone(),
                        group_root: group.root,
                        group_size: group.members.len(),
                        is_root: true,
                        has_children,
                        expanded,
                        targets,
                        icon,
                    }),
                });
                if expanded {
                    for child in group.members.iter().skip(1) {
                        let child_icon = self.resolve_icon(child.executable_path.as_deref());
                        category_rows.push(FlatRow {
                            kind: RowKind::Process(FlatProcess {
                                process: child.clone(),
                                group_root: group.root,
                                group_size: group.members.len(),
                                is_root: false,
                                has_children: false,
                                expanded: false,
                                targets: vec![ProcessTarget {
                                    key: child.key,
                                    name: child.name.clone(),
                                    efficiency_mode: child.efficiency_mode,
                                }],
                                icon: child_icon,
                            }),
                        });
                    }
                }
            }
            if group_count > 0 {
                rows.push(FlatRow {
                    kind: RowKind::Section(format!("{} ({group_count})", category.title())),
                });
                rows.extend(category_rows);
            }
        }
        self.rows = rows;
        if let Some(selected) = self.selected
            && !self
                .rows
                .iter()
                .any(|row| row.process_key() == Some(selected))
        {
            self.selected = None;
        }
        if let Some(menu) = &self.menu {
            let key = self.selected.unwrap_or(menu.group_root);
            if !self.rows.iter().any(|row| row.process_key() == Some(key)) {
                self.menu = None;
            }
        }
    }

    fn tree_targets_for(&self, data: &FlatProcess) -> Vec<ProcessTarget> {
        let Some(snapshot) = &self.snapshot else {
            return data.targets.clone();
        };
        let mut included: HashSet<ProcessKey> =
            data.targets.iter().map(|target| target.key).collect();
        let mut parent_pids: HashSet<u32> =
            data.targets.iter().map(|target| target.key.pid).collect();
        loop {
            let mut added = false;
            for process in &snapshot.processes {
                if parent_pids.contains(&process.parent_pid) && included.insert(process.key) {
                    parent_pids.insert(process.key.pid);
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
        let mut processes: Vec<&ProcessSnapshot> = snapshot
            .processes
            .iter()
            .filter(|process| included.contains(&process.key))
            .collect();
        // The end-task message names the first target.
        processes.sort_by_key(|process| process.key != data.process.key);
        processes
            .into_iter()
            .map(|process| ProcessTarget {
                key: process.key,
                name: process.name.clone(),
                efficiency_mode: process.efficiency_mode,
            })
            .collect()
    }

    fn apply_resize_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.resizing else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.resizing = None;
            self.persist_preferences(cx);
            cx.notify();
            return;
        }
        let delta = (event.position.x - drag.start_x).as_f32();
        let width = (drag.start_width + delta)
            .max(COLUMN_MIN[drag.column])
            .min(1400.0);
        if (self.widths[drag.column] - width).abs() > 0.01 {
            self.widths[drag.column] = width;
            cx.notify();
        }
    }

    fn toggle_sort(&mut self, column: ProcessSortColumn, cx: &mut Context<Self>) {
        self.sort = self.sort.toggled(column);
        self.rebuild_rows();
        self.persist_preferences(cx);
        cx.notify();
    }

    fn toggle_details_sort(&mut self, column: DetailsColumn, cx: &mut Context<Self>) {
        if self.details_sort_column == column {
            self.details_sort_descending = !self.details_sort_descending;
        } else {
            self.details_sort_column = column;
            self.details_sort_descending = column.is_numeric();
        }
        self.persist_preferences(cx);
        cx.notify();
    }

    fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        if self.theme_mode != mode {
            self.theme_mode = mode;
            self.persist_preferences(cx);
            cx.notify();
        }
    }

    fn set_refresh_ms(&mut self, refresh_ms: u64, cx: &mut Context<Self>) {
        if !matches!(refresh_ms, 1000 | 2000 | 5000) || self.refresh_ms == refresh_ms {
            return;
        }
        self.refresh_ms = refresh_ms;
        self.refresh_interval.store(refresh_ms, Ordering::Relaxed);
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
        self.widths = COLUMN_DEFAULT;
        self.name_auto_grow = true;
        self.sort = ProcessSort::default();
        self.details_sort_column = DetailsColumn::Name;
        self.details_sort_descending = false;
        self.rebuild_rows();
        self.persist_preferences(cx);
        self.show_notice(true, "Table layout reset.", cx);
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
        self.confirm_end_task = true;
        self.restore_last_page = true;
        self.refresh_ms = 1000;
        self.refresh_interval.store(1000, Ordering::Relaxed);
        self.widths = COLUMN_DEFAULT;
        self.name_auto_grow = true;
        self.sort = ProcessSort::default();
        self.details_sort_column = DetailsColumn::Name;
        self.details_sort_descending = false;
        self.selected_resource = ResourceKey::Cpu;
        self.perf_view_all = false;
        self.show_all_adapters = false;
        self.view = View::Processes;
        self.rebuild_rows();
        self.persist_preferences(cx);
        self.show_notice(true, "Settings reset to defaults.", cx);
        cx.notify();
    }

    fn toggle_group(&mut self, root: ProcessKey, cx: &mut Context<Self>) {
        if !self.expanded.remove(&root) {
            self.expanded.insert(root);
        }
        self.rebuild_rows();
        cx.notify();
    }

    fn send_command(&mut self, command: AppCommand, cx: &mut Context<Self>) {
        if self.commands.send(command).is_err() {
            self.show_notice(false, "Action worker unavailable", cx);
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
        self.selected = Some(key);
        self.query_focused = false;
        self.modal = ModalState::None;
        let details = process_details(&data.process);
        let tree_targets = self.tree_targets_for(data);
        self.menu = Some(MenuState {
            x,
            y,
            group_root: data.group_root,
            has_children: data.group_size > 1,
            expanded: self.expanded.contains(&data.group_root),
            targets: data.targets.clone(),
            tree_targets,
            process: data.process.clone(),
            display_name: data.process.display_name().to_string(),
            path: data.process.executable_path.clone(),
            efficiency_enabled: !data.targets.iter().all(|t| t.efficiency_mode),
            details,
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
        let prompt = end_task_prompt(process.display_name(), &main, &targets, tree);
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

    fn copy_selected_details(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.selected_row() else {
            return;
        };
        let details = process_details(&data.process);
        cx.write_to_clipboard(ClipboardItem::new_string(details));
        self.show_notice(true, "Process details copied to the clipboard.", cx);
    }

    fn select_process_row(
        &mut self,
        offset: isize,
        absolute: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let indices: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| matches!(row.kind, RowKind::Process(_)))
            .map(|(index, _)| index)
            .collect();
        if indices.is_empty() {
            return;
        }
        let current = self.selected.and_then(|key| {
            indices
                .iter()
                .position(|&index| self.rows[index].process_key() == Some(key))
        });
        let next = match absolute {
            Some(0) => 0,
            Some(_) => indices.len() - 1,
            None => match current {
                Some(position) => {
                    (position as isize + offset).clamp(0, indices.len() as isize - 1) as usize
                }
                None => {
                    if offset >= 0 {
                        0
                    } else {
                        indices.len() - 1
                    }
                }
            },
        };
        let index = indices[next];
        if let Some(key) = self.rows[index].process_key() {
            self.selected = Some(key);
            self.query_focused = false;
            self.list_scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn toggle_selected_group(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.selected_row() else {
            return;
        };
        if data.is_root && data.has_children {
            self.toggle_group(data.group_root, cx);
        }
    }

    fn filtered_details(&self) -> Vec<ProcessSnapshot> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let query = self.details_query.trim().to_ascii_lowercase();
        let mut rows: Vec<ProcessSnapshot> = snapshot
            .processes
            .iter()
            .filter(|process| {
                if query.is_empty() {
                    return true;
                }
                process.name.to_ascii_lowercase().contains(&query)
                    || process.key.pid.to_string().contains(&query)
                    || process
                        .details
                        .user_name
                        .as_deref()
                        .is_some_and(|value| value.to_ascii_lowercase().contains(&query))
                    || process
                        .executable_path
                        .as_deref()
                        .is_some_and(|value| value.to_ascii_lowercase().contains(&query))
                    || process
                        .details
                        .command_line
                        .as_deref()
                        .is_some_and(|value| value.to_ascii_lowercase().contains(&query))
            })
            .cloned()
            .collect();
        let column = self.details_sort_column;
        let descending = self.details_sort_descending;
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
                DetailsColumn::Priority => {
                    compare_option_text(&a.details.priority, &b.details.priority)
                }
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
        let query = self.services_query.trim().to_ascii_lowercase();
        snapshot
            .system
            .services
            .iter()
            .filter(|service| {
                if query.is_empty() {
                    return true;
                }
                service.name.to_ascii_lowercase().contains(&query)
                    || service.display_name.to_ascii_lowercase().contains(&query)
                    || service.description.to_ascii_lowercase().contains(&query)
                    || service.group.to_ascii_lowercase().contains(&query)
                    || service.state.label().to_ascii_lowercase().contains(&query)
                    || service
                        .pid
                        .is_some_and(|pid| pid.to_string().contains(&query))
            })
            .cloned()
            .collect()
    }

    fn select_details_row(
        &mut self,
        offset: isize,
        absolute: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let rows = self.filtered_details();
        if rows.is_empty() {
            return;
        }
        let current = self
            .details_selected
            .and_then(|key| rows.iter().position(|process| process.key == key));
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
        self.details_selected = Some(rows[next].key);
        self.details_query_focused = false;
        self.details_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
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
        self.services_query_focused = false;
        self.services_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn selected_detail(&self) -> Option<ProcessSnapshot> {
        let key = self.details_selected?;
        self.snapshot
            .as_ref()?
            .processes
            .iter()
            .find(|process| process.key == key)
            .cloned()
    }

    fn selected_service(&self) -> Option<ServiceSnapshot> {
        let name = self.services_selected.as_deref()?;
        self.snapshot
            .as_ref()?
            .system
            .services
            .iter()
            .find(|service| service.name == name)
            .cloned()
    }

    fn request_end_selected_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(process) = self.selected_detail() else {
            return;
        };
        let targets = vec![ProcessTarget {
            key: process.key,
            name: process.name.clone(),
            efficiency_mode: process.efficiency_mode,
        }];
        self.open_end_dialog(&process, targets, false, window, cx);
    }

    fn tree_targets_for_process(&self, process: &ProcessSnapshot) -> Vec<ProcessTarget> {
        let mut targets = vec![ProcessTarget {
            key: process.key,
            name: process.name.clone(),
            efficiency_mode: process.efficiency_mode,
        }];
        let Some(snapshot) = &self.snapshot else {
            return targets;
        };
        let mut included: HashSet<ProcessKey> = HashSet::from([process.key]);
        let mut parent_pids: HashSet<u32> = HashSet::from([process.key.pid]);
        loop {
            let mut added = false;
            for candidate in &snapshot.processes {
                if parent_pids.contains(&candidate.parent_pid) && included.insert(candidate.key) {
                    parent_pids.insert(candidate.key.pid);
                    targets.push(ProcessTarget {
                        key: candidate.key,
                        name: candidate.name.clone(),
                        efficiency_mode: candidate.efficiency_mode,
                    });
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
        targets
    }

    fn open_details_menu(
        &mut self,
        process: ProcessSnapshot,
        x: Pixels,
        y: Pixels,
        cx: &mut Context<Self>,
    ) {
        self.details_selected = Some(process.key);
        self.details_query_focused = false;
        self.modal = ModalState::None;
        let targets = vec![ProcessTarget {
            key: process.key,
            name: process.name.clone(),
            efficiency_mode: process.efficiency_mode,
        }];
        let tree_targets = self.tree_targets_for_process(&process);
        self.menu = Some(MenuState {
            x,
            y,
            group_root: process.key,
            has_children: false,
            expanded: false,
            targets,
            tree_targets,
            details: process_details(&process),
            display_name: process.display_name().to_string(),
            path: process.executable_path.clone(),
            efficiency_enabled: !process.efficiency_mode,
            process,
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

        match self.modal.clone() {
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
            ModalState::NetworkActivation => {
                if key == "escape" {
                    self.modal = ModalState::None;
                    window.focus(&self.focus, cx);
                } else if key == "enter" {
                    self.send_command(AppCommand::RelaunchElevated, cx);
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
            ModalState::None => {}
        }

        if self.menu.is_some() {
            if key == "escape" {
                self.menu = None;
                cx.notify();
            }
            return;
        }

        if control && key == "1" {
            self.set_view(View::Processes, window, cx);
            return;
        }
        if control && key == "2" {
            self.set_view(View::Performance, window, cx);
            return;
        }
        if control && key == "3" {
            self.set_view(View::Details, window, cx);
            return;
        }
        if control && key == "4" {
            self.set_view(View::Services, window, cx);
            return;
        }
        if control && key == "," {
            self.set_view(View::Settings, window, cx);
            return;
        }
        if control && key.eq_ignore_ascii_case("f") {
            match self.view {
                View::Processes => {
                    self.query_focused = true;
                }
                View::Details => {
                    self.details_query_focused = true;
                }
                View::Services => {
                    self.services_query_focused = true;
                }
                View::Performance | View::Settings => {}
            }
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        if self.view == View::Performance {
            if !control && !alt {
                match key {
                    "[" | "up" => self.cycle_resource(-1, cx),
                    "]" | "down" => self.cycle_resource(1, cx),
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                        if let Ok(index) = key.parse::<usize>() {
                            self.select_resource_by_index(index.saturating_sub(1), cx);
                        }
                    }
                    "v" => {
                        let next = !self.perf_view_all;
                        self.set_perf_view_all(next, cx);
                    }
                    "a" => {
                        let next = !self.show_all_adapters;
                        self.set_show_all_adapters(next, cx);
                    }
                    "escape" if self.perf_view_all => self.set_perf_view_all(false, cx),
                    _ => {}
                }
            }
            return;
        }
        if self.view == View::Settings {
            return;
        }
        if self.view == View::Details {
            if control && key.eq_ignore_ascii_case("c") {
                if let Some(process) = self.selected_detail() {
                    cx.write_to_clipboard(ClipboardItem::new_string(process_details(&process)));
                    self.show_notice(true, "Process details copied to the clipboard.", cx);
                }
                return;
            }
            match key {
                "down" => self.select_details_row(1, None, cx),
                "up" => self.select_details_row(-1, None, cx),
                "home" => self.select_details_row(0, Some(0), cx),
                "end" => self.select_details_row(0, Some(usize::MAX), cx),
                "pageup" => self.select_details_row(-10, None, cx),
                "pagedown" => self.select_details_row(10, None, cx),
                "delete" => {
                    if self.details_selected.is_some() {
                        self.request_end_selected_details(window, cx);
                    }
                }
                "escape" => {
                    if !self.details_query.is_empty() {
                        self.details_query.clear();
                    }
                    self.details_query_focused = false;
                    cx.notify();
                }
                "backspace" => {
                    if self.details_query.pop().is_some() {
                        cx.notify();
                    }
                }
                _ => {
                    if let Some(ch) = typed
                        && !control
                        && !alt
                    {
                        self.details_query_focused = true;
                        self.details_query.push_str(ch);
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
                        self.services_query.clear();
                    }
                    self.services_query_focused = false;
                    cx.notify();
                }
                "backspace" => {
                    if self.services_query.pop().is_some() {
                        cx.notify();
                    }
                }
                _ => {
                    if let Some(ch) = typed
                        && !control
                        && !alt
                    {
                        self.services_query_focused = true;
                        self.services_query.push_str(ch);
                        cx.notify();
                    }
                }
            }
            return;
        }
        if control && key.eq_ignore_ascii_case("c") {
            if self.selected.is_some() {
                self.copy_selected_details(cx);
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
            "delete" => {
                if self.selected.is_some() {
                    self.request_end_selected(window, cx);
                }
            }
            "enter" => self.toggle_selected_group(cx),
            "escape" => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.rebuild_rows();
                }
                self.query_focused = false;
                cx.notify();
            }
            "backspace" => {
                if self.query.pop().is_some() {
                    self.rebuild_rows();
                    cx.notify();
                }
            }
            _ => {
                if let Some(ch) = typed
                    && !control
                    && !alt
                {
                    self.query_focused = true;
                    self.query.push_str(ch);
                    self.rebuild_rows();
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
        let viewport = window.viewport_size();
        let compact = viewport.width.as_f32() < 1120.0;
        let sidebar_width = if compact {
            SIDEBAR_COMPACT_WIDTH
        } else {
            SIDEBAR_WIDTH
        };
        let available = (viewport.width.as_f32() - sidebar_width - 32.0).max(320.0);
        let fixed_sum: f32 = self.widths[1..].iter().sum();
        let mut render_widths = self.widths;
        if self.name_auto_grow {
            render_widths[0] = (available - fixed_sum).max(COLUMN_MIN[0]);
        }
        let table_width = render_widths.iter().sum::<f32>().max(available);

        let (cpu, memory, disk, network, gpu) = match &self.snapshot {
            Some(snapshot) => {
                let system = &snapshot.system;
                (
                    Some(system.cpu_percent),
                    Some(system.memory_used_percent()),
                    system.disk_busy_percent,
                    system.network_percent,
                    system.gpu_percent,
                )
            }
            None => (None, None, None, None, None),
        };
        let percents = [
            format_percent_header(cpu),
            format_percent_header(memory),
            format_percent_header(disk),
            format_percent_header(network),
            format_percent_header(gpu),
        ];

        let has_selection = self.selected_row().is_some();
        let entity = cx.entity();
        let row_count = self.rows.len();
        let total_memory = self
            .snapshot
            .as_ref()
            .map(|s| s.system.physical_total_bytes)
            .unwrap_or(0);
        let focus = self.focus.clone();
        let search_focused = self.query_focused;
        let modal_state = self.modal.clone();
        let query_empty = self.query.is_empty();
        let list_scroll = self.list_scroll.clone();

        let title = div()
            .text_2xl()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child("Processes");
        let search_text = if query_empty {
            "Type a name, publisher, or PID to search".to_string()
        } else {
            format!("{}{}", self.query, if search_focused { "|" } else { "" })
        };
        let mut search = div()
            .id("tm-search")
            .flex()
            .flex_row()
            .items_center()
            .h(px(32.0))
            .pl(px(12.0))
            .pr(px(6.0))
            .rounded_md()
            .border_1()
            .border_color(rgb(if search_focused { 0x4c7fb8 } else { 0x383838 }))
            .bg(rgb(0x282828))
            .text_color(rgb(if query_empty { DIM } else { TEXT }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.query_focused = true;
                    window.focus(&this.focus, cx);
                    cx.notify();
                }),
            )
            .child(div().flex_1().min_w(px(0.0)).truncate().child(search_text));
        if !query_empty {
            search = search.child(
                div()
                    .id("tm-search-clear")
                    .ml(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(22.0))
                    .h(px(22.0))
                    .rounded_sm()
                    .text_color(rgb(MUTED))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x3a3a3a)).text_color(rgb(TEXT)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.query.clear();
                            this.query_focused = true;
                            this.rebuild_rows();
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }),
                    )
                    .child("×"),
            );
        }

        let mut buttons = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(toolbar_button(
                "tm-run",
                "\u{E710}",
                "Run new task",
                true,
                cx.listener(|this, _, window, cx| this.open_run_dialog(window, cx)),
            ))
            .child(toolbar_button(
                "tm-end",
                "\u{E733}",
                "End task",
                has_selection,
                cx.listener(|this, _, window, cx| this.request_end_selected(window, cx)),
            ))
            .child(toolbar_button(
                "tm-eff",
                "\u{F1E8}",
                "Efficiency mode",
                has_selection,
                cx.listener(|this, _, _, cx| this.toggle_selected_efficiency(cx)),
            ))
            .child(toolbar_button(
                "tm-pause",
                if self.paused { "\u{E768}" } else { "\u{E769}" },
                if self.paused { "Resume" } else { "Pause" },
                true,
                cx.listener(|this, _, _, cx| {
                    this.paused = !this.paused;
                    cx.notify();
                }),
            ));
        let (network_access, network_error) = self
            .snapshot
            .as_ref()
            .map(|snapshot| {
                (
                    snapshot.system.integration.network_access,
                    snapshot.system.integration.network_error_code,
                )
            })
            .unwrap_or((NetworkAccess::Unavailable, None));
        let network_inactive = match network_access {
            NetworkAccess::Active => false,
            NetworkAccess::Ready => network_error.is_some(),
            _ => true,
        };
        if network_inactive {
            let label = match network_access {
                NetworkAccess::NeedsSetup => "Network: activate",
                NetworkAccess::Ready => "Network: error",
                NetworkAccess::Unavailable => "Network unavailable",
                _ => "Network data",
            };
            let open_activation_modal = matches!(network_access, NetworkAccess::NeedsSetup);
            buttons = buttons.child(flat_action_button(
                "tm-network-setup",
                label,
                true,
                cx.listener(move |this, _, window, cx| {
                    if open_activation_modal {
                        this.modal = ModalState::NetworkActivation;
                        window.focus(&this.focus, cx);
                        cx.notify();
                    } else {
                        this.set_view(View::Settings, window, cx);
                    }
                }),
            ));
        }

        let toolbar = if compact {
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap_3()
                .px_4()
                .py_3()
                .bg(rgb(0x202020))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(title)
                        .child(buttons),
                )
                .child(search.w_full())
        } else {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_4()
                .h(px(64.0))
                .px_5()
                .flex_shrink_0()
                .bg(rgb(0x202020))
                .child(title)
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .justify_center()
                        .child(search.w(px(310.0))),
                )
                .child(buttons)
        };

        let mut table_inner = div()
            .flex()
            .flex_col()
            .w(px(table_width))
            .flex_shrink_0()
            .flex_1()
            .min_h(px(0.0))
            .child(render_header(self.sort, percents, render_widths, cx));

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
                        cx.processor(move |this, range: Range<usize>, _window, _cx| {
                            let mut items = Vec::with_capacity(range.len());
                            for index in range {
                                let Some(row) = this.rows.get(index).cloned() else {
                                    continue;
                                };
                                match row.kind {
                                    RowKind::Section(title) => {
                                        items.push(
                                            div()
                                                .id(("sec", index))
                                                .flex()
                                                .items_center()
                                                .h(px(32.0))
                                                .px_3()
                                                .bg(rgb(TABLE_BG))
                                                .text_color(rgb(TEXT))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child(title)
                                                .into_any_element(),
                                        );
                                    }
                                    RowKind::Process(data) => {
                                        let key = data.process.key;
                                        let group_root = data.group_root;
                                        let is_group = data.is_root && data.has_children;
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
                                                    this.selected = Some(key);
                                                    this.query_focused = false;
                                                    if is_group {
                                                        if !this.expanded.remove(&group_root) {
                                                            this.expanded.insert(group_root);
                                                        }
                                                        this.rebuild_rows();
                                                    }
                                                    cx.notify();
                                                });
                                            })
                                            .on_mouse_down(MouseButton::Right, {
                                                let right_entity = right_entity.clone();
                                                move |event, _window, cx| {
                                                    right_entity.update(cx, |this, cx| {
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
                                        row = row.child(name_cell(&data, render_widths[0]));
                                        row = row.child(text_cell(
                                            if data.process.efficiency_mode {
                                                "Efficiency mode"
                                            } else {
                                                ""
                                            },
                                            render_widths[1],
                                            if selected { TEXT } else { GREEN },
                                        ));
                                        row = row.child(text_cell(
                                            data.process.publisher.as_deref().unwrap_or("—"),
                                            render_widths[2],
                                            if selected { TEXT } else { MUTED },
                                        ));
                                        row = row.child(metric_cell(
                                            format!(
                                                "{}%",
                                                format_percent(data.process.cpu_percent)
                                            ),
                                            render_widths[3],
                                            heat_hex(3, &data.process, total_memory),
                                        ));
                                        row = row.child(metric_cell(
                                            format_ram(data.process.private_working_set_bytes),
                                            render_widths[4],
                                            heat_hex(4, &data.process, total_memory),
                                        ));
                                        row = row.child(metric_cell(
                                            format_disk_rate(data.process.disk_bytes_per_sec),
                                            render_widths[5],
                                            heat_hex(5, &data.process, total_memory),
                                        ));
                                        row = row.child(metric_cell(
                                            format_network_rate(
                                                data.process.network_megabits_per_sec,
                                            ),
                                            render_widths[6],
                                            heat_hex(6, &data.process, total_memory),
                                        ));
                                        row = row.child(metric_cell(
                                            format_gpu_percent(data.process.gpu_percent),
                                            render_widths[7],
                                            heat_hex(7, &data.process, total_memory),
                                        ));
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
            .child(
                div()
                    .id("table-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0))
                    .track_scroll(&self.process_h_scroll)
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .child(table_inner),
            );

        let sidebar = render_sidebar(self.view, compact, cx);
        let system_snapshot = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.system.clone());
        let history = self.history.clone();
        let main_panel: AnyElement = match self.view {
            View::Processes => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .child(toolbar)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h(px(0.0))
                        .p_2()
                        .child(table_card),
                )
                .into_any_element(),
            View::Performance => performance_view(
                system_snapshot,
                &history,
                self.paused,
                compact,
                &self.selected_resource,
                self.perf_view_all,
                self.show_all_adapters,
                cx,
            ),
            View::Details => {
                let rows = self.filtered_details();
                details_view(
                    rows,
                    self.details_selected,
                    self.details_sort_column,
                    self.details_sort_descending,
                    &self.details_query,
                    self.details_query_focused,
                    total_memory,
                    self.details_scroll.clone(),
                    self.details_h_scroll.clone(),
                    compact,
                    cx,
                )
            }
            View::Services => {
                let services = self.filtered_services();
                services_view(
                    services,
                    self.services_selected.as_deref(),
                    &self.services_query,
                    self.services_query_focused,
                    self.services_scroll.clone(),
                    self.services_h_scroll.clone(),
                    compact,
                    cx,
                )
            }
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
            }))
            .capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                if this.resizing.take().is_some() {
                    this.persist_preferences(cx);
                    cx.notify();
                }
            }))
            .child(sidebar)
            .child(main_panel);

        if let Some((ok, notice)) = self.notice.clone() {
            root = root.child(
                div()
                    .id("spike-notice")
                    .absolute()
                    .right(px(16.0))
                    .bottom(px(16.0))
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
                    .child(notice),
            );
        }

        if let Some(menu) = self.menu.clone() {
            let max_x = (viewport.width.as_f32() - 240.0).max(8.0);
            let max_y = (viewport.height.as_f32() - 330.0).max(8.0);
            let menu_x = menu.x.as_f32().min(max_x).max(8.0);
            let menu_y = menu.y.as_f32().min(max_y).max(8.0);
            let backdrop = div()
                .id("spike-menu-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.menu = None;
                        cx.notify();
                    }),
                );
            let mut menu_el = div()
                .id("spike-menu")
                .absolute()
                .left(px(menu_x))
                .top(px(menu_y))
                .w(px(230.0))
                .occlude()
                .flex()
                .flex_col()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(0x3a3a3a))
                .bg(rgb(0x2b2b2b))
                .text_color(rgb(TEXT));
            if menu.has_children {
                let root_key = menu.group_root;
                menu_el = menu_el.child(menu_item(
                    "spike-menu-toggle",
                    if menu.expanded { "Collapse" } else { "Expand" },
                    cx.listener(move |this, _, _, cx| {
                        this.menu = None;
                        this.toggle_group(root_key, cx);
                    }),
                ));
                menu_el = menu_el.child(div().h(px(1.0)).w_full().bg(rgb(0x3a3a3a)).my_1());
            }
            let targets = menu.targets.clone();
            let end_process = menu.process.clone();
            menu_el = menu_el.child(menu_item(
                "tm-menu-end",
                "End task",
                cx.listener(move |this, _, window, cx| {
                    this.open_end_dialog(&end_process, targets.clone(), false, window, cx);
                }),
            ));
            let tree_targets = menu.tree_targets.clone();
            let tree_process = menu.process.clone();
            menu_el = menu_el.child(menu_item(
                "tm-menu-end-tree",
                "End process tree",
                cx.listener(move |this, _, window, cx| {
                    this.open_end_dialog(&tree_process, tree_targets.clone(), true, window, cx);
                }),
            ));
            let eff_targets = menu.targets.clone();
            menu_el = menu_el.child(menu_item(
                "spike-menu-eff",
                if menu.efficiency_enabled {
                    "Efficiency mode"
                } else {
                    "Turn off efficiency mode"
                },
                cx.listener(move |this, _, _, cx| {
                    let enabled = !eff_targets.iter().all(|t| t.efficiency_mode);
                    this.send_command(
                        AppCommand::SetEfficiencyMode {
                            targets: eff_targets.clone(),
                            enabled,
                        },
                        cx,
                    );
                }),
            ));
            menu_el = menu_el.child(div().h(px(1.0)).w_full().bg(rgb(0x3a3a3a)).my_1());
            let menu_process = menu.process.clone();
            menu_el = menu_el.child(menu_item(
                "tm-menu-details",
                "Details",
                cx.listener(move |this, _, window, cx| {
                    this.menu = None;
                    this.modal = ModalState::Details {
                        process: Box::new(menu_process.clone()),
                    };
                    window.focus(&this.focus, cx);
                    cx.notify();
                }),
            ));
            let open_details_key = menu.process.key;
            menu_el = menu_el.child(menu_item(
                "tm-menu-open-details",
                "Open in Details",
                cx.listener(move |this, _, window, cx| {
                    this.details_selected = Some(open_details_key);
                    this.details_query.clear();
                    this.set_view(View::Details, window, cx);
                }),
            ));
            if let Some(path) = menu.path.clone() {
                let name = menu.display_name.clone();
                menu_el = menu_el.child(menu_item(
                    "spike-menu-open",
                    "Open file location",
                    cx.listener(move |this, _, _, cx| {
                        this.send_command(
                            AppCommand::OpenFileLocation {
                                display_name: name.clone(),
                                path: path.clone(),
                            },
                            cx,
                        );
                    }),
                ));
            } else {
                menu_el =
                    menu_el.child(menu_item_disabled("spike-menu-open", "Open file location"));
            }
            let details = menu.details.clone();
            menu_el = menu_el.child(menu_item(
                "spike-menu-copy",
                "Copy details",
                cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(details.clone()));
                    this.menu = None;
                    this.show_notice(true, "Process details copied to the clipboard.", cx);
                }),
            ));
            root = root.child(backdrop).child(menu_el);
        }

        match modal_state {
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
                                    .border_color(rgb(if admin { 0x4c9be8 } else { 0x6a6a6a }))
                                    .bg(rgb(if admin { 0x2f6fb0 } else { 0x202020 }))
                                    .text_xs()
                                    .text_color(rgb(0xffffff))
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
                let rows = details_rows(&process);
                let details_text = process_details(&process);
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
                            .child("Turn on per-process Network"),
                    )
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .child("Windows requires administrator access for per-process Network data. Restart Oxet as administrator to turn it on now. No Windows sign-out is needed."),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(DIM))
                            .child("Restarting closes this window after you approve the Windows administrator prompt."),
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
                                "Restart as administrator",
                                cx.listener(|this, _, _, cx| {
                                    this.send_command(AppCommand::RelaunchElevated, cx);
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

fn render_sidebar(view: View, compact: bool, cx: &mut Context<SpikeApp>) -> AnyElement {
    let width = if compact {
        SIDEBAR_COMPACT_WIDTH
    } else {
        SIDEBAR_WIDTH
    };
    let mut sidebar = div()
        .id("tm-sidebar")
        .flex()
        .flex_col()
        .h_full()
        .w(px(width))
        .flex_shrink_0()
        .bg(rgb(0x171717))
        .border_r_1()
        .border_color(rgb(0x343434))
        .py(px(14.0))
        .px(px(if compact { 6.0 } else { 12.0 }))
        .gap_2();

    let badge = div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(32.0))
        .h(px(30.0))
        .bg(rgb(0x2563eb))
        .text_color(rgb(0xffffff))
        .font_weight(gpui::FontWeight::BOLD)
        .text_lg()
        .child("O");
    if compact {
        sidebar = sidebar.child(div().flex().justify_center().mb_2().child(badge));
    } else {
        sidebar = sidebar.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(48.0))
                .px(px(6.0))
                .mb_2()
                .child(badge)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT))
                                .child("Oxet"),
                        )
                        .child(div().text_xs().text_color(rgb(DIM)).child("Task Manager")),
                ),
        );
    }

    if !compact {
        sidebar = sidebar.child(
            div()
                .px(px(8.0))
                .pt(px(6.0))
                .pb(px(2.0))
                .text_xs()
                .text_color(rgb(DIM))
                .child("MONITOR"),
        );
    }

    let nav_item = |id: &'static str,
                    glyph: &'static str,
                    label: &'static str,
                    target: View,
                    active: bool|
     -> AnyElement {
        let mut item = div()
            .id(id)
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .h(px(38.0))
            .w_full()
            .cursor_pointer()
            .aria_label(label)
            .bg(rgb(if active { 0x223247 } else { 0x171717 }))
            .text_color(rgb(if active { 0xdbeafe } else { MUTED }))
            .hover(|s| s.bg(rgb(0x222222)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| this.set_view(target, window, cx)),
            );
        if compact {
            item = item.justify_center();
        } else {
            item = item.gap_3().px(px(10.0));
        }
        item = item.child(
            div()
                .font_family("Segoe Fluent Icons")
                .text_lg()
                .child(glyph.to_string()),
        );
        if !compact {
            item = item.child(div().child(label.to_string()));
        }
        item.into_any_element()
    };

    sidebar = sidebar
        .child(nav_item(
            "tm-nav-processes",
            "\u{E8FD}",
            "Processes",
            View::Processes,
            view == View::Processes,
        ))
        .child(nav_item(
            "tm-nav-performance",
            "\u{E9D2}",
            "Performance",
            View::Performance,
            view == View::Performance,
        ))
        .child(nav_item(
            "tm-nav-details",
            "\u{E8A5}",
            "Details",
            View::Details,
            view == View::Details,
        ))
        .child(nav_item(
            "tm-nav-services",
            "\u{E90F}",
            "Services",
            View::Services,
            view == View::Services,
        ));
    sidebar = sidebar.child(div().flex_1());
    if !compact {
        sidebar = sidebar.child(
            div()
                .px(px(8.0))
                .pb(px(6.0))
                .text_xs()
                .text_color(rgb(DIM))
                .child("Ctrl+1  Processes\nCtrl+2  Performance\nCtrl+3  Details\nCtrl+4  Services"),
        );
    }
    sidebar = sidebar
        .child(div().h(px(1.0)).w_full().bg(rgb(0x2a2a2a)).mb_1())
        .child(nav_item(
            "tm-nav-settings",
            "\u{E713}",
            "Settings",
            View::Settings,
            view == View::Settings,
        ));
    sidebar.into_any_element()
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
        .min_w(px(0.0))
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
                "Dedicated memory".into(),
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
                "Shared memory".into(),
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

fn small_graph_panel(
    label: &str,
    current: &str,
    series: &[f64],
    accent: u32,
    unit: GraphUnit,
    floor_max: f64,
    height: f32,
) -> AnyElement {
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
        .child(line_graph(
            series, accent, height, true, false, unit, floor_max,
        ))
        .into_any_element()
}

fn performance_detail(
    system: &SystemSnapshot,
    histories: &ResourceHistories,
    item: &ResourceItem,
    compact: bool,
) -> AnyElement {
    let (unit, floor) = unit_for_item(item);
    let main_series = histories.main_series(&item.key);
    let mut detail = div()
        .id("perf-detail")
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .overflow_y_scroll()
        .px(px(if compact { 16.0 } else { 24.0 }))
        .py(px(16.0))
        .gap_4()
        .child(
            div()
                .flex()
                .flex_row()
                .items_end()
                .justify_between()
                .gap_4()
                .w_full()
                .child(
                    div()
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
                        ),
                )
                .child(
                    div()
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
                        .child(div().text_xs().text_color(rgb(DIM)).child("Current")),
                ),
        )
        .child(
            div()
                .w_full()
                .border_1()
                .border_color(rgb(0x343434))
                .child(line_graph(
                    &main_series,
                    item.accent,
                    if compact { 166.0 } else { 226.0 },
                    true,
                    true,
                    unit,
                    floor,
                )),
        );

    match &item.kind {
        ResourceKind::Cpu => {
            let core_count = system.devices.cpu.per_core_percent.len();
            if core_count > 0 {
                let per_row = if compact { 2 } else { 4 };
                let mut grid = div().flex().flex_col().gap_2().w_full();
                for (row_index, chunk) in (0..core_count)
                    .collect::<Vec<_>>()
                    .chunks(per_row)
                    .enumerate()
                {
                    let mut row = div().flex().flex_row().gap_2().w_full();
                    for core in chunk {
                        let core_series: Vec<f64> = histories
                            .cpu_cores
                            .get(*core)
                            .map(|series| series.iter().copied().collect())
                            .unwrap_or_default();
                        let current = system
                            .devices
                            .cpu
                            .per_core_percent
                            .get(*core)
                            .copied()
                            .unwrap_or(0.0);
                        row = row.child(small_graph_panel(
                            &format!("CPU {core}"),
                            &format!("{}%", format_percent(current)),
                            &core_series,
                            item.accent,
                            GraphUnit::Percent,
                            100.0,
                            44.0,
                        ));
                    }
                    for _ in chunk.len()..per_row {
                        row = row.child(div().flex_1());
                    }
                    grid = grid.child(row);
                    let _ = row_index;
                }
                detail = detail.child(grid);
            }
        }
        ResourceKind::Memory => {
            detail = detail.child(memory_composition_bar(system));
        }
        ResourceKind::Disk(disk) => {
            if let Some(history) = histories.disks.get(&disk.index) {
                let read: Vec<f64> = history.read.iter().copied().collect();
                let write: Vec<f64> = history.write.iter().copied().collect();
                detail = detail.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_3()
                        .w_full()
                        .child(small_graph_panel(
                            "Read",
                            &format_bytes_per_sec(disk.read_bytes_per_sec.unwrap_or(0.0)),
                            &read,
                            item.accent,
                            GraphUnit::BytesPerSecond,
                            1024.0 * 1024.0,
                            74.0,
                        ))
                        .child(small_graph_panel(
                            "Write",
                            &format_bytes_per_sec(disk.write_bytes_per_sec.unwrap_or(0.0)),
                            &write,
                            item.accent,
                            GraphUnit::BytesPerSecond,
                            1024.0 * 1024.0,
                            74.0,
                        )),
                );
            }
        }
        ResourceKind::Network(network) => {
            if let Some(history) = histories.networks.get(&network.key) {
                let send: Vec<f64> = history.send.iter().copied().collect();
                let receive: Vec<f64> = history.receive.iter().copied().collect();
                detail = detail.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_3()
                        .w_full()
                        .child(small_graph_panel(
                            "Send",
                            &format_rate_short(network.send_bytes_per_sec.unwrap_or(0.0)),
                            &send,
                            item.accent,
                            GraphUnit::BitsPerSecond,
                            125.0,
                            74.0,
                        ))
                        .child(small_graph_panel(
                            "Receive",
                            &format_rate_short(network.receive_bytes_per_sec.unwrap_or(0.0)),
                            &receive,
                            item.accent,
                            GraphUnit::BitsPerSecond,
                            125.0,
                            74.0,
                        )),
                );
            }
        }
        ResourceKind::Gpu(gpu) => {
            if let Some(history) = histories.gpus.get(&gpu.key) {
                let dedicated: Vec<f64> = history.dedicated.iter().copied().collect();
                let shared: Vec<f64> = history.shared.iter().copied().collect();
                detail = detail.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_3()
                        .w_full()
                        .child(small_graph_panel(
                            "Dedicated GPU memory",
                            &gpu.dedicated_memory_used_bytes
                                .map(format_bytes)
                                .unwrap_or_else(|| "—".into()),
                            &dedicated,
                            item.accent,
                            GraphUnit::Bytes,
                            1024.0 * 1024.0 * 64.0,
                            74.0,
                        ))
                        .child(small_graph_panel(
                            "Shared GPU memory",
                            &gpu.shared_memory_used_bytes
                                .map(format_bytes)
                                .unwrap_or_else(|| "—".into()),
                            &shared,
                            item.accent,
                            GraphUnit::Bytes,
                            1024.0 * 1024.0 * 64.0,
                            74.0,
                        )),
                );
            }
        }
    }

    let stats = resource_stats(system, histories, item);
    let per_row = if compact { 2 } else { 3 };
    let mut stat_rows = div().flex().flex_col().w_full().gap_4().pt_1();
    for chunk in stats.chunks(per_row) {
        let mut row = div().flex().flex_row().w_full().gap_5();
        for (label, value) in chunk {
            row = row.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .gap_1()
                    .child(div().text_xs().text_color(rgb(DIM)).child(label.clone()))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child(value.clone()),
                    ),
            );
        }
        for _ in chunk.len()..per_row {
            row = row.child(div().flex_1());
        }
        stat_rows = stat_rows.child(row);
    }
    detail = detail.child(stat_rows);
    detail.into_any_element()
}

fn performance_tile(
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
                .child(line_graph(
                    &series,
                    item.accent,
                    if compact { 92.0 } else { 116.0 },
                    true,
                    true,
                    unit,
                    floor,
                )),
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

#[allow(clippy::too_many_arguments)]
fn performance_view(
    system: Option<SystemSnapshot>,
    histories: &ResourceHistories,
    paused: bool,
    compact: bool,
    selected: &ResourceKey,
    view_all: bool,
    show_all_adapters: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let items = system
        .as_ref()
        .map(|system| build_resource_items(system, show_all_adapters))
        .unwrap_or_default();
    let active_key = if items.iter().any(|item| &item.key == selected) {
        selected.clone()
    } else {
        items
            .first()
            .map(|item| item.key.clone())
            .unwrap_or(ResourceKey::Cpu)
    };
    let has_extra = system.as_ref().is_some_and(has_extra_adapters);

    let mut controls = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(flat_button(
            "perf-tab-view",
            "Tab view",
            !view_all,
            cx.listener(|this, _, _, cx| this.set_perf_view_all(false, cx)),
        ))
        .child(flat_button(
            "perf-view-all",
            "View all",
            view_all,
            cx.listener(|this, _, _, cx| this.set_perf_view_all(true, cx)),
        ));
    if has_extra {
        controls = controls.child(flat_button(
            "perf-show-all-adapters",
            "Show all adapters",
            show_all_adapters,
            cx.listener(|this, _, _, cx| {
                let next = !this.show_all_adapters;
                this.set_show_all_adapters(next, cx);
            }),
        ));
    }
    controls = controls.child(flat_button(
        "perf-pause",
        if paused { "Resume" } else { "Pause" },
        false,
        cx.listener(|this, _, _, cx| {
            this.paused = !this.paused;
            cx.notify();
        }),
    ));

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .h(px(60.0))
        .px(px(if compact { 16.0 } else { 20.0 }))
        .flex_shrink_0()
        .bg(rgb(0x202020))
        .border_b_1()
        .border_color(rgb(0x2a2a2a))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_2xl()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child("Performance"),
                )
                .child(div().text_xs().text_color(rgb(DIM)).child(if paused {
                    "Paused — history frozen"
                } else {
                    "Live system activity · 60-sample history"
                })),
        )
        .child(controls);

    let body: AnyElement = if let Some(system) = system {
        if items.is_empty() {
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_color(rgb(DIM))
                .child("Waiting for performance data…")
                .into_any_element()
        } else if view_all {
            let mut grid = div()
                .id("perf-all-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .overflow_y_scroll()
                .p_4()
                .gap_4();
            let per_row = if compact { 1 } else { 2 };
            for chunk in items.chunks(per_row) {
                let mut row = div().flex().flex_row().w_full().gap_4().items_stretch();
                for item in chunk {
                    row = row.child(div().flex_1().min_w(px(0.0)).child(performance_tile(
                        item,
                        histories,
                        item.key == active_key,
                        compact,
                        cx,
                    )));
                }
                for _ in chunk.len()..per_row {
                    row = row.child(div().flex_1());
                }
                grid = grid.child(row);
            }
            grid.into_any_element()
        } else if compact {
            let mut tabs = div()
                .flex()
                .flex_row()
                .w_full()
                .h(px(54.0))
                .flex_shrink_0()
                .bg(rgb(0x181818))
                .border_b_1()
                .border_color(rgb(0x2a2a2a));
            for item in &items {
                tabs = tabs.child(perf_tab_pill(item, item.key == active_key, cx));
            }
            let active_item = items
                .iter()
                .find(|item| item.key == active_key)
                .unwrap_or(&items[0]);
            let detail = performance_detail(&system, histories, active_item, compact);
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .child(tabs)
                .child(detail)
                .into_any_element()
        } else {
            let mut list = div()
                .id("perf-tab-scroll")
                .flex()
                .flex_col()
                .w(px(226.0))
                .flex_shrink_0()
                .h_full()
                .bg(rgb(0x181818))
                .border_r_1()
                .border_color(rgb(0x2a2a2a))
                .overflow_y_scroll()
                .py_1();
            for item in &items {
                let mini = histories.main_series(&item.key);
                list = list.child(perf_resource_row(item, item.key == active_key, &mini, cx));
            }
            let active_item = items
                .iter()
                .find(|item| item.key == active_key)
                .unwrap_or(&items[0]);
            let detail = performance_detail(&system, histories, active_item, compact);
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .child(list)
                .child(detail)
                .into_any_element()
        }
    } else {
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_color(rgb(DIM))
            .child("Waiting for performance data…")
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .bg(rgb(BG))
        .child(header)
        .child(body)
        .into_any_element()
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
    id: &'static str,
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
    let mut cell = div()
        .flex()
        .items_center()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .px_2()
        .truncate()
        .text_color(rgb(color))
        .child(text);
    if align_right {
        cell = cell.justify_end();
    }
    cell.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn details_view(
    rows: Vec<ProcessSnapshot>,
    selected: Option<ProcessKey>,
    sort_column: DetailsColumn,
    sort_descending: bool,
    query: &str,
    query_focused: bool,
    total_memory: u64,
    scroll: UniformListScrollHandle,
    h_scroll: ScrollHandle,
    compact: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let table_width: f32 = DetailsColumn::ALL.iter().map(|column| column.width()).sum();
    let row_count = rows.len();

    let search_text = if query.is_empty() {
        "Type a name, PID, user, path, or command line to search".to_string()
    } else {
        format!("{query}{}", if query_focused { "|" } else { "" })
    };
    let query_empty = query.is_empty();
    let mut search = div()
        .id("details-search")
        .flex()
        .flex_row()
        .items_center()
        .h(px(32.0))
        .pl(px(12.0))
        .pr(px(6.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(if query_focused { 0x4c7fb8 } else { 0x383838 }))
        .bg(rgb(0x282828))
        .text_color(rgb(if query_empty { DIM } else { TEXT }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                this.details_query_focused = true;
                window.focus(&this.focus, cx);
                cx.notify();
            }),
        )
        .child(div().flex_1().min_w(px(0.0)).truncate().child(search_text));
    if !query_empty {
        search = search.child(
            div()
                .id("details-search-clear")
                .ml(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .w(px(22.0))
                .h(px(22.0))
                .text_color(rgb(MUTED))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0x3a3a3a)).text_color(rgb(TEXT)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.details_query.clear();
                        this.details_query_focused = true;
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }),
                )
                .child("x"),
        );
    }

    let toolbar = if compact {
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_3()
            .px_4()
            .py_3()
            .bg(rgb(0x202020))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Details"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(DIM))
                            .child(format!("{row_count} processes")),
                    ),
            )
            .child(search.w_full())
    } else {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_4()
            .h(px(64.0))
            .px_5()
            .flex_shrink_0()
            .bg(rgb(0x202020))
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Details"),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .justify_center()
                    .child(search.w(px(460.0))),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(DIM))
                    .child(format!("{row_count} processes")),
            )
    };

    let mut header = div()
        .id("details-header")
        .flex()
        .flex_row()
        .items_stretch()
        .h(px(42.0))
        .w(px(table_width))
        .flex_shrink_0()
        .bg(rgb(HEADER_BG))
        .border_b_1()
        .border_color(rgb(0x343434));
    for column in DetailsColumn::ALL {
        let width = column.width();
        let arrow = if sort_column == column {
            if sort_descending { "  v" } else { "  ^" }
        } else {
            ""
        };
        let mut cell = div()
            .id(SharedString::from(format!(
                "details-head-{}",
                column.index()
            )))
            .relative()
            .flex()
            .items_center()
            .h_full()
            .w(px(width))
            .flex_shrink_0()
            .px_2()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0x2d2d2d)))
            .text_xs()
            .text_color(rgb(if sort_column == column { TEXT } else { MUTED }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.toggle_details_sort(column, cx)),
            )
            .child(format!("{}{}", column.label(), arrow));
        if column.is_numeric() {
            cell = cell.justify_end();
        }
        header = header.child(cell);
    }

    let entity = cx.entity();
    let body = if row_count == 0 {
        div()
            .flex()
            .justify_center()
            .pt(px(48.0))
            .text_color(rgb(DIM))
            .child(if query_empty {
                "Waiting for process details."
            } else {
                "No processes match your search."
            })
            .into_any_element()
    } else {
        let entity_for_rows = entity.clone();
        uniform_list(
            "details-rows",
            row_count,
            cx.processor(move |_this, range: Range<usize>, _window, _cx| {
                let mut items = Vec::with_capacity(range.len());
                for index in range {
                    let Some(process) = rows.get(index) else {
                        continue;
                    };
                    let key = process.key;
                    let is_selected = selected == Some(key);
                    let left_entity = entity_for_rows.clone();
                    let right_entity = entity_for_rows.clone();
                    let right_process = process.clone();
                    let mut row = div()
                        .id(("details-row", index))
                        .flex()
                        .flex_row()
                        .items_center()
                        .h(px(32.0))
                        .w(px(table_width))
                        .flex_shrink_0()
                        .bg(rgb(if is_selected { SELECTED_BG } else { TABLE_BG }))
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            left_entity.update(cx, |this, cx| {
                                this.details_selected = Some(key);
                                this.details_query_focused = false;
                                cx.notify();
                            });
                        })
                        .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                            right_entity.update(cx, |this, cx| {
                                this.open_details_menu(
                                    right_process.clone(),
                                    event.position.x,
                                    event.position.y,
                                    cx,
                                );
                            });
                        });
                    if !is_selected {
                        row = row.hover(|style| style.bg(rgb(0x26282b)));
                    }
                    let text_color = TEXT;
                    let muted_color = if is_selected { TEXT } else { MUTED };
                    let details = &process.details;
                    row = row
                        .child(detail_cell(
                            process.name.clone(),
                            DetailsColumn::Name.width(),
                            false,
                            text_color,
                        ))
                        .child(detail_cell(
                            process.key.pid.to_string(),
                            DetailsColumn::Pid.width(),
                            true,
                            muted_color,
                        ))
                        .child(detail_cell(
                            if details.suspended {
                                "Suspended".to_string()
                            } else {
                                "Running".to_string()
                            },
                            DetailsColumn::Status.width(),
                            false,
                            muted_color,
                        ))
                        .child(detail_cell(
                            details.user_name.clone().unwrap_or_else(|| "-".to_string()),
                            DetailsColumn::User.width(),
                            false,
                            muted_color,
                        ))
                        .child(metric_cell(
                            format!("{}%", format_percent(process.cpu_percent)),
                            DetailsColumn::Cpu.width(),
                            heat_hex(3, process, 0),
                        ))
                        .child(metric_cell(
                            format_ram(process.private_working_set_bytes),
                            DetailsColumn::Memory.width(),
                            heat_hex(4, process, total_memory),
                        ))
                        .child(detail_cell(
                            format_bytes(details.commit_bytes),
                            DetailsColumn::Commit.width(),
                            true,
                            muted_color,
                        ))
                        .child(detail_cell(
                            format_bytes(details.paged_pool_bytes),
                            DetailsColumn::PagedPool.width(),
                            true,
                            muted_color,
                        ))
                        .child(detail_cell(
                            format_bytes(details.nonpaged_pool_bytes),
                            DetailsColumn::NonpagedPool.width(),
                            true,
                            muted_color,
                        ))
                        .child(detail_cell(
                            details.priority.clone().unwrap_or_else(|| "-".to_string()),
                            DetailsColumn::Priority.width(),
                            false,
                            muted_color,
                        ))
                        .child(detail_cell(
                            format_cpu_time(details.cpu_time_100ns),
                            DetailsColumn::CpuTime.width(),
                            true,
                            muted_color,
                        ))
                        .child(detail_cell(
                            details.thread_count.to_string(),
                            DetailsColumn::Threads.width(),
                            true,
                            muted_color,
                        ))
                        .child(detail_cell(
                            details.handle_count.to_string(),
                            DetailsColumn::Handles.width(),
                            true,
                            muted_color,
                        ))
                        .child(detail_cell(
                            details.platform.clone().unwrap_or_else(|| "-".to_string()),
                            DetailsColumn::Platform.width(),
                            false,
                            muted_color,
                        ))
                        .child(detail_cell(
                            details
                                .architecture
                                .clone()
                                .unwrap_or_else(|| "-".to_string()),
                            DetailsColumn::Architecture.width(),
                            false,
                            muted_color,
                        ))
                        .child(detail_cell(
                            format_started_time(process.key.start_time_100ns),
                            DetailsColumn::StartTime.width(),
                            false,
                            muted_color,
                        ))
                        .child(detail_cell(
                            process
                                .executable_path
                                .clone()
                                .unwrap_or_else(|| "-".to_string()),
                            DetailsColumn::Path.width(),
                            false,
                            muted_color,
                        ))
                        .child(detail_cell(
                            details
                                .command_line
                                .clone()
                                .unwrap_or_else(|| "-".to_string()),
                            DetailsColumn::CommandLine.width(),
                            false,
                            muted_color,
                        ));
                    items.push(row.into_any_element());
                }
                items
            }),
        )
        .track_scroll(&scroll)
        .restrict_scroll_to_axis()
        .size_full()
        .into_any_element()
    };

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
        .child(
            div()
                .id("details-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .min_w(px(0.0))
                .track_scroll(&h_scroll)
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(table_width))
                        .flex_shrink_0()
                        .flex_1()
                        .min_h(px(0.0))
                        .child(header)
                        .child(div().flex().flex_col().flex_1().min_h(px(0.0)).child(body)),
                ),
        );

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .child(toolbar)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .p_2()
                .child(table_card),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn services_view(
    services: Vec<ServiceSnapshot>,
    selected: Option<&str>,
    query: &str,
    query_focused: bool,
    scroll: UniformListScrollHandle,
    h_scroll: ScrollHandle,
    compact: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    const NAME_W: f32 = 220.0;
    const PID_W: f32 = 72.0;
    const DESC_W: f32 = 520.0;
    const STATUS_W: f32 = 110.0;
    const GROUP_W: f32 = 210.0;
    let table_width = NAME_W + PID_W + DESC_W + STATUS_W + GROUP_W;
    let row_count = services.len();
    let selected_service = selected.and_then(|name| {
        services
            .iter()
            .find(|service| service.name == name)
            .cloned()
    });
    let can_start = selected_service
        .as_ref()
        .is_some_and(|service| service.state.is_stopped());
    let can_stop = selected_service
        .as_ref()
        .is_some_and(|service| service.state.is_running() && service.accepts_stop);
    let can_restart = selected_service.as_ref().is_some_and(|service| {
        (service.state.is_running() && service.accepts_stop) || service.state.is_stopped()
    });

    let query_empty = query.is_empty();
    let search_text = if query_empty {
        "Type a name, PID, description, status, or group to search".to_string()
    } else {
        format!("{query}{}", if query_focused { "|" } else { "" })
    };
    let mut search = div()
        .id("services-search")
        .flex()
        .flex_row()
        .items_center()
        .h(px(32.0))
        .pl(px(12.0))
        .pr(px(6.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(if query_focused { 0x4c7fb8 } else { 0x383838 }))
        .bg(rgb(0x282828))
        .text_color(rgb(if query_empty { DIM } else { TEXT }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                this.services_query_focused = true;
                window.focus(&this.focus, cx);
                cx.notify();
            }),
        )
        .child(div().flex_1().min_w(px(0.0)).truncate().child(search_text));
    if !query_empty {
        search = search.child(
            div()
                .id("services-search-clear")
                .ml(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .w(px(22.0))
                .h(px(22.0))
                .text_color(rgb(MUTED))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0x3a3a3a)).text_color(rgb(TEXT)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.services_query.clear();
                        this.services_query_focused = true;
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }),
                )
                .child("x"),
        );
    }

    let action_button = |id: &'static str,
                         label: &'static str,
                         enabled: bool,
                         action: ServiceAction,
                         cx: &mut Context<SpikeApp>| {
        flat_action_button(
            id,
            label,
            enabled,
            cx.listener(move |this, _, window, cx| {
                if let Some(service) = this.selected_service() {
                    this.request_service_action(&service, action, window, cx);
                }
            }),
        )
    };
    let buttons = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(action_button(
            "service-start",
            "Start",
            can_start,
            ServiceAction::Start,
            cx,
        ))
        .child(action_button(
            "service-stop",
            "Stop",
            can_stop,
            ServiceAction::Stop,
            cx,
        ))
        .child(action_button(
            "service-restart",
            "Restart",
            can_restart,
            ServiceAction::Restart,
            cx,
        ))
        .child(flat_action_button(
            "service-open",
            "Open Services",
            true,
            cx.listener(|this, _, _, cx| this.send_command(AppCommand::OpenServices, cx)),
        ));

    let toolbar = if compact {
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_3()
            .px_4()
            .py_3()
            .bg(rgb(0x202020))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Services"),
                    )
                    .child(buttons),
            )
            .child(search.w_full())
    } else {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_4()
            .h(px(64.0))
            .px_5()
            .flex_shrink_0()
            .bg(rgb(0x202020))
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Services"),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .justify_center()
                    .child(search.w(px(420.0))),
            )
            .child(buttons)
    };

    let widths = [NAME_W, PID_W, DESC_W, STATUS_W, GROUP_W];
    let labels = ["Name", "PID", "Description", "Status", "Group"];
    let right_flags = [false, true, false, false, false];
    let mut header = div()
        .id("services-header")
        .flex()
        .flex_row()
        .items_stretch()
        .h(px(42.0))
        .w(px(table_width))
        .flex_shrink_0()
        .bg(rgb(HEADER_BG))
        .border_b_1()
        .border_color(rgb(0x343434));
    for index in 0..labels.len() {
        let mut cell = div()
            .flex()
            .items_center()
            .h_full()
            .w(px(widths[index]))
            .flex_shrink_0()
            .px_2()
            .text_xs()
            .text_color(rgb(MUTED))
            .child(labels[index]);
        if right_flags[index] {
            cell = cell.justify_end();
        }
        header = header.child(cell);
    }

    let entity = cx.entity();
    let body = if row_count == 0 {
        div()
            .flex()
            .justify_center()
            .pt(px(48.0))
            .text_color(rgb(DIM))
            .child(if query_empty {
                "Waiting for service data."
            } else {
                "No services match your search."
            })
            .into_any_element()
    } else {
        let entity_for_rows = entity.clone();
        let selected_name = selected.map(str::to_string);
        uniform_list(
            "services-rows",
            row_count,
            cx.processor(move |_this, range: Range<usize>, _window, _cx| {
                let mut items = Vec::with_capacity(range.len());
                for index in range {
                    let Some(service) = services.get(index) else {
                        continue;
                    };
                    let name = service.name.clone();
                    let is_selected = selected_name.as_deref() == Some(service.name.as_str());
                    let left_entity = entity_for_rows.clone();
                    let mut row = div()
                        .id(("service-row", index))
                        .flex()
                        .flex_row()
                        .items_center()
                        .h(px(32.0))
                        .w(px(table_width))
                        .flex_shrink_0()
                        .bg(rgb(if is_selected { SELECTED_BG } else { TABLE_BG }))
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            left_entity.update(cx, |this, cx| {
                                this.services_selected = Some(name.clone());
                                this.services_query_focused = false;
                                cx.notify();
                            });
                        });
                    if !is_selected {
                        row = row.hover(|style| style.bg(rgb(0x26282b)));
                    }
                    let status_color = match service.state {
                        ServiceState::Running => GREEN,
                        ServiceState::Stopped => MUTED,
                        ServiceState::Unknown => DIM,
                        _ => NETWORK_COLOR,
                    };
                    row = row
                        .child(detail_cell(service.name.clone(), NAME_W, false, TEXT))
                        .child(detail_cell(
                            service
                                .pid
                                .map(|pid| pid.to_string())
                                .unwrap_or_else(|| "-".to_string()),
                            PID_W,
                            true,
                            if is_selected { TEXT } else { MUTED },
                        ))
                        .child(detail_cell(
                            if service.description.is_empty() {
                                "-".to_string()
                            } else {
                                service.description.clone()
                            },
                            DESC_W,
                            false,
                            if is_selected { TEXT } else { MUTED },
                        ))
                        .child(detail_cell(
                            service.state.label().to_string(),
                            STATUS_W,
                            false,
                            if is_selected { TEXT } else { status_color },
                        ))
                        .child(detail_cell(
                            if service.group.is_empty() {
                                "-".to_string()
                            } else {
                                service.group.clone()
                            },
                            GROUP_W,
                            false,
                            if is_selected { TEXT } else { MUTED },
                        ));
                    items.push(row.into_any_element());
                }
                items
            }),
        )
        .track_scroll(&scroll)
        .restrict_scroll_to_axis()
        .size_full()
        .into_any_element()
    };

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
        .child(
            div()
                .id("services-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .min_w(px(0.0))
                .track_scroll(&h_scroll)
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(table_width))
                        .flex_shrink_0()
                        .flex_1()
                        .min_h(px(0.0))
                        .child(header)
                        .child(div().flex().flex_col().flex_1().min_h(px(0.0)).child(body)),
                ),
        );

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .child(toolbar)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .p_2()
                .child(table_card),
        )
        .into_any_element()
}

fn settings_row(title: &str, description: &str, control: AnyElement) -> AnyElement {
    div()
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
    let mut section = div().flex().flex_col().w_full().child(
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

    let network_control: AnyElement = match integration.network_access {
        NetworkAccess::NeedsSetup => flat_action_button(
            "settings-network-admin-setup",
            "Restart as administrator",
            true,
            cx.listener(|this, _, _, cx| {
                this.send_command(AppCommand::RelaunchElevated, cx);
            }),
        ),
        NetworkAccess::Active => div()
            .flex()
            .items_center()
            .h(px(28.0))
            .px_3()
            .text_color(rgb(GREEN))
            .child("Active")
            .into_any_element(),
        NetworkAccess::Ready => {
            if let Some(code) = integration.network_error_code {
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(28.0))
                            .px_3()
                            .border_1()
                            .border_color(rgb(0x844545))
                            .text_color(rgb(TEXT))
                            .child(format!("ETW error {code}")),
                    )
                    .child(flat_action_button(
                        "settings-network-admin-retry",
                        "Restart as administrator",
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.send_command(AppCommand::RelaunchElevated, cx);
                        }),
                    ))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .h(px(28.0))
                    .px_3()
                    .text_color(rgb(GREEN))
                    .child("Starting...")
                    .into_any_element()
            }
        }
        NetworkAccess::Unavailable => div()
            .flex()
            .items_center()
            .h(px(28.0))
            .px_3()
            .text_color(rgb(DIM))
            .child("Unavailable")
            .into_any_element(),
    };
    let network_description = match integration.network_access {
        NetworkAccess::NeedsSetup => {
            "Per-process Network cells need Windows ETW access. Windows grants this provider only to administrators, so restart Oxet as administrator. No sign-out is needed."
        }
        NetworkAccess::Active => {
            "Per-process network traffic is live. The Network column shows real Mbps for every process."
        }
        NetworkAccess::Ready if integration.network_error_code.is_some() => {
            "Access is granted, but Windows refused to start the real-time ETW session. Restart as administrator to retry with elevated access, and report the error code if it persists."
        }
        NetworkAccess::Ready => {
            "Access is granted. The ETW monitor is starting; per-process network data will appear shortly."
        }
        NetworkAccess::Unavailable => "Per-process network access is unavailable on this system.",
    };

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

    let behavior = vec![
        settings_row(
            "Refresh interval",
            "How often Oxet samples processes, services, and devices.",
            refresh_buttons.into_any_element(),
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

    let layout = vec![
        settings_row(
            "Reset table layout",
            "Restore default process column widths, sorting, and Details sorting.",
            flat_action_button(
                "settings-reset-layout",
                "Reset layout",
                true,
                cx.listener(|this, _, _, cx| this.reset_layout(cx)),
            ),
        ),
        settings_row(
            "Reset all settings",
            "Restore appearance, behavior, integration view state, and layouts to defaults. Window position is kept.",
            flat_action_button(
                "settings-reset-all",
                "Reset all settings",
                true,
                cx.listener(|this, _, _, cx| this.reset_all_settings(cx)),
            ),
        ),
    ];

    let content = div()
        .id("settings-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .px(px(if compact { 16.0 } else { 24.0 }))
        .py_4()
        .gap_4()
        .child(settings_section(
            "Appearance",
            vec![settings_row(
                "Theme",
                "Choose a dark palette, a light palette, or follow the Windows app theme.",
                theme_buttons.into_any_element(),
            )],
        ))
        .child(settings_section(
            "Integration",
            vec![
                settings_row(
                    "Per-process network access",
                    network_description,
                    network_control,
                ),
                settings_row(
                    "Replace Windows Task Manager",
                    tm_description,
                    tm_control,
                ),
            ],
        ))
        .child(settings_section("Behavior", behavior))
        .child(settings_section("Layout", layout))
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
                    "Private working set stays under 50 MB at idle with no background process after exit.",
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
        .child(
            div()
                .text_2xl()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Settings"),
        )
        .child(div().text_xs().text_color(rgb(DIM)).child("Ctrl+,"));

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .child(header)
        .child(content)
        .into_any_element()
}

fn render_header(
    sort: ProcessSort,
    percents: [String; 5],
    widths: [f32; COLUMN_COUNT],
    cx: &mut Context<SpikeApp>,
) -> impl IntoElement {
    let arrow = |column: Column| -> &'static str {
        if sort.column != column.sort_column() {
            return "";
        }
        match sort.direction {
            SortDirection::Ascending => " ↑",
            SortDirection::Descending => " ↓",
        }
    };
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
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if this.resizing.take().is_some() {
                    cx.notify();
                }
            }),
        );
    for column in Column::ALL {
        let idx = column.index();
        let width = widths[idx];
        let label = format!("{}{}", column.label(), arrow(column));
        let mut cell = div()
            .id(("header-cell", idx))
            .relative()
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
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let _ = event;
                    this.toggle_sort(column.sort_column(), cx);
                }),
            );
        if column.is_metric() {
            let percent = percents[idx - 3].clone();
            cell = cell
                .flex_col()
                .items_end()
                .justify_center()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child(percent),
                )
                .child(div().text_xs().text_color(rgb(MUTED)).child(label));
        } else {
            cell = cell
                .justify_start()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(label);
        }
        cell = cell.child(
            div()
                .id(("col-sep", idx))
                .absolute()
                .right_0()
                .top_1()
                .bottom_1()
                .w(px(1.0))
                .bg(rgb(0x343434)),
        );
        cell = cell.child(
            div()
                .id(("col-resize", idx))
                .absolute()
                .right(px(-5.0))
                .top_0()
                .h(px(48.0))
                .w(px(10.0))
                .cursor_col_resize()
                .hover(|s| s.bg(rgb(0x4a4a4a)))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if this.resizing.take().is_some() {
                            this.persist_preferences(cx);
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                        cx.stop_propagation();
                        let start_width = if idx == 0 {
                            widths[0]
                        } else {
                            this.widths[idx]
                        };
                        if idx == 0 {
                            this.widths[0] = start_width;
                            this.name_auto_grow = false;
                        }
                        this.resizing = Some(ResizeDrag {
                            column: idx,
                            start_x: event.position.x,
                            start_width,
                        });
                        cx.notify();
                    }),
                ),
        );
        header = header.child(cell);
    }
    header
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

fn menu_item(
    id: &'static str,
    label: &'static str,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(30.0))
        .w_full()
        .px_3()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x3a3a3a)))
        .on_mouse_down(MouseButton::Left, handler)
        .child(label)
}

fn menu_item_disabled(id: &'static str, label: &'static str) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(30.0))
        .w_full()
        .px_3()
        .text_color(rgb(DIM))
        .child(label)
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
        .hover(|s| s.bg(rgb(0x3a3a3a)))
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
        .text_color(rgb(0xffffff))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x3b7dc0)))
        .on_mouse_down(MouseButton::Left, handler)
        .child(label)
}

fn name_cell(data: &FlatProcess, width: f32) -> impl IntoElement {
    let indent = if data.is_root { 0.0 } else { 16.0 };
    let mut cell = div()
        .flex()
        .flex_row()
        .items_center()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .pl(px(12.0 + indent))
        .pr(px(6.0));
    if data.is_root && data.has_children {
        cell = cell.child(
            div()
                .w(px(16.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(MUTED))
                .child(if data.expanded { "▾" } else { "▸" }),
        );
    } else {
        cell = cell.child(div().w(px(16.0)).flex_shrink_0());
    }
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
    cell.child(icon).child(
        div()
            .ml(px(8.0))
            .flex_1()
            .min_w(px(0.0))
            .truncate()
            .text_color(rgb(if data.is_root { TEXT } else { MUTED }))
            .child(data.process.display_name().to_string()),
    )
}

fn text_cell(text: &str, width: f32, color: u32) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .px_2()
        .truncate()
        .text_color(rgb(color))
        .child(text.to_string())
}

fn metric_cell(text: String, width: f32, bg: u32) -> impl IntoElement {
    let color = if text == "—" { DIM } else { TEXT };
    div()
        .flex()
        .justify_end()
        .items_center()
        .w(px(width))
        .flex_shrink_0()
        .h(px(26.0))
        .px_1()
        .bg(rgb(bg))
        .text_color(rgb(color))
        .child(text)
}

fn heat_hex(index: usize, process: &ProcessSnapshot, total_memory: u64) -> u32 {
    let raw = match index {
        3 => (process.cpu_percent / 100.0).clamp(0.0, 1.0),
        4 => {
            if total_memory == 0 {
                0.0
            } else {
                ((process.private_working_set_bytes.unwrap_or(0) as f64 / total_memory as f64)
                    * 4.0)
                    .clamp(0.0, 1.0) as f32
            }
        }
        5 => ((process.disk_bytes_per_sec / 1_000_000.0) / 50.0)
            .sqrt()
            .clamp(0.0, 1.0) as f32,
        6 => (process.network_megabits_per_sec.unwrap_or(0.0) / 100.0)
            .sqrt()
            .clamp(0.0, 1.0) as f32,
        7 => (process.gpu_percent.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0),
        _ => 0.0,
    };
    let t = if raw <= 0.0005 {
        0.0
    } else {
        0.18 + 0.82 * raw.sqrt()
    };
    if theme::is_light() {
        blend_hex(0xe8f1fb, 0xb6d7fa, t)
    } else {
        blend_hex(HEAT_BASE, HEAT_TOP, t)
    }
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
    Some(list.into_any_element())
}

fn process_details(process: &ProcessSnapshot) -> String {
    let details = &process.details;
    format!(
        "{} (PID {})\nPublisher: {}\nStatus: {}\nUser: {}\nArchitecture: {}\nPriority: {}\nCPU: {}%\nCPU time: {}\nPrivate working set: {}\nWorking set (total): {}\nPrivate commit: {}\nPaged pool: {}\nNP pool: {}\nThreads: {}\nHandles: {}\nDisk: {}\nNetwork: {}\nGPU: {}\nStarted: {}\nPath: {}\nCommand line: {}",
        process.name,
        process.key.pid,
        process.publisher.as_deref().unwrap_or("—"),
        if process.efficiency_mode {
            "Efficiency mode"
        } else {
            "Normal"
        },
        details.user_name.as_deref().unwrap_or("—"),
        details.architecture.as_deref().unwrap_or("—"),
        details.priority.as_deref().unwrap_or("—"),
        format_percent(process.cpu_percent),
        format_cpu_time(details.cpu_time_100ns),
        format_ram(process.private_working_set_bytes),
        format_ram(process.working_set_bytes),
        format_bytes(process.private_bytes),
        format_bytes(details.paged_pool_bytes),
        format_bytes(details.nonpaged_pool_bytes),
        details.thread_count,
        details.handle_count,
        format_disk_rate(process.disk_bytes_per_sec),
        format_network_rate(process.network_megabits_per_sec),
        format_gpu_percent(process.gpu_percent),
        format_started_time(process.key.start_time_100ns),
        process.executable_path.as_deref().unwrap_or("—"),
        details.command_line.as_deref().unwrap_or("—"),
    )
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

fn details_rows(process: &ProcessSnapshot) -> Vec<(&'static str, String)> {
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
            "Memory (private WS)",
            format_ram(process.private_working_set_bytes),
        ),
        ("Working set (total)", format_ram(process.working_set_bytes)),
        ("Private commit", format_bytes(process.private_bytes)),
        ("Disk", format_disk_rate(process.disk_bytes_per_sec)),
        (
            "Network",
            format_network_rate(process.network_megabits_per_sec),
        ),
        ("GPU", format_gpu_percent(process.gpu_percent)),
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

    let title = wide_string("Oxet Task Manager");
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

    let title = wide_string("Oxet Task Manager");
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

    let title: Vec<u16> = "Oxet Task Manager"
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

pub fn run(
    snapshots: Receiver<Snapshot>,
    commands: Sender<AppCommand>,
    results: Receiver<ActionResult>,
    refresh_interval: Arc<AtomicU64>,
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
                        title: Some("Oxet Task Manager".into()),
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
                    let app = cx
                        .new(|cx| SpikeApp::new(snapshots, commands, results, prefs, interval, cx));
                    app.update(cx, |this, cx| {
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
    }
}
