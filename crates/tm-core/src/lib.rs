//! Framework-free domain model, rate calculations, and query helpers for Oxet
//! Task Manager.

mod colors;
mod command;
mod devices;
mod end_prompt;
mod find;
mod format;
mod group;
mod history;
mod keys;
mod layout;
mod model;
mod outside;
mod own_command;
mod parts;
mod priority;
mod query;
mod section;
mod tracker;
mod tree;

pub use colors::{
    ColorEntries, ColorPart, Colors, Hsv, channels, color_entry, color_text, contrast, is_bright,
    parse_color,
};
pub use command::{ActionResult, AppCommand, ProcessTarget, ServiceAction, UserSessionAction};
pub use devices::{
    DeviceRef, DeviceSetup, GraphSize, ListSide, PerformanceSetup, Scope, device_refs,
};
pub use end_prompt::{EndPrompt, end_task_prompt};
pub use find::match_rank;
pub use format::{
    format_bytes, format_disk_rate, format_estimated_watts, format_gpu_percent,
    format_network_rate, format_percent, format_percent_header, format_power_watts_header,
};
pub use group::{ProcessCategory, ProcessGroup, build_process_groups};
pub use history::{
    DEFAULT_HISTORY_MINUTES, HISTORY_MINUTES_CHOICES, MAX_HISTORY_BYTES, MAX_SAMPLES_PER_PROCESS,
    ProcessHistory, ProcessSample, history_capacity, sanitize_history_minutes,
};
pub use keys::{KeyAction, Keys, ShortcutMistake, Shortcuts};
pub use layout::{
    EditHistory, HiddenPart, Layout, LayoutContent, LayoutError, LayoutSet, SavedSort, Side,
    TabBar, TabStyle,
};
pub use model::{
    CpuDeviceSnapshot, CpuTimes, DevicesSnapshot, DiskDeviceSnapshot, GpuDeviceSnapshot,
    IntegrationStatus, NetworkAccess, NetworkDeviceSnapshot, PowerUsage, ProcessDetails,
    ProcessIsolation, ProcessKey, ProcessReading, ProcessSnapshot, ServiceSnapshot, ServiceState,
    SessionState, Snapshot, StartupAppSnapshot, StartupSource, StartupStatus, StartupTarget,
    SystemReading, SystemSnapshot, TaskManagerIntegration, UserSessionSnapshot, clean_description,
    one_line, reveal,
};
pub use outside::{Touched, device_aliases};
pub use own_command::{
    Approval, CommandError, CommandTarget, MAX_COMMAND_NAME, OwnCommand, Prepared,
};
pub use parts::{
    Area, BuiltIn, CATALOG_REVISION, COMMAND_AREAS, DataNeeds, DeviceKind, Page, PartSpec, catalog,
    forget_own_part, own_command_id, own_part_id, own_parts, part, set_own_part,
};
pub use priority::{PermanentPriorities, Priority};
pub use query::{ProcessSort, ProcessSortColumn, SortDirection, filter_processes, sort_processes};
pub use section::{GroupBy, Section, sections};
pub use tracker::RateTracker;
pub use tree::{TreeRow, is_child_of, parent_of, process_tree, tree_rows};
