//! Framework-free domain model, rate calculations, and query helpers for Oxet
//! Task Manager.

mod assist;
mod command;
mod devices;
mod end_prompt;
mod format;
mod group;
mod layout;
mod model;
mod own_command;
mod parts;
mod query;
mod tracker;
mod tree;

pub use assist::{
    AssistError, Changed, DeviceNames, Edit, MAX_EDITS, MAX_LAYOUTS, NamedDevice, Touched,
    change_layout, create_layout, rename_layout, switch_layout,
};
pub use command::{ActionResult, AppCommand, ProcessTarget, ServiceAction};
pub use devices::{
    DeviceRef, DeviceSetup, GraphSize, ListSide, PerformanceSetup, Scope, device_refs,
};
pub use end_prompt::{EndPrompt, end_task_prompt};
pub use format::{
    format_bytes, format_disk_rate, format_gpu_percent, format_network_rate, format_percent,
    format_percent_header,
};
pub use group::{ProcessCategory, ProcessGroup, build_process_groups};
pub use layout::{
    EditHistory, HiddenPart, Layout, LayoutContent, LayoutError, LayoutSet, SavedSort, Side,
    TabBar, TabStyle,
};
pub use model::{
    CpuDeviceSnapshot, CpuTimes, DevicesSnapshot, DiskDeviceSnapshot, GpuDeviceSnapshot,
    IntegrationStatus, NetworkAccess, NetworkDeviceSnapshot, ProcessDetails, ProcessKey,
    ProcessReading, ProcessSnapshot, ServiceSnapshot, ServiceState, Snapshot, SystemReading,
    SystemSnapshot, TaskManagerIntegration, clean_description, one_line, reveal,
};
pub use own_command::{
    Approval, CommandError, CommandTarget, MAX_COMMAND_NAME, OwnCommand, Prepared,
};
pub use parts::{
    Area, BuiltIn, CATALOG_REVISION, COMMAND_AREAS, DataNeeds, DeviceKind, Page, PartSpec, catalog,
    forget_own_part, own_command_id, own_part_id, own_parts, part, set_own_part,
};
pub use query::{ProcessSort, ProcessSortColumn, SortDirection, filter_processes, sort_processes};
pub use tracker::RateTracker;
pub use tree::{is_child_of, process_tree};
