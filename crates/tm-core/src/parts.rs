//! Catalog of every interface part a layout can show, hide, or move.
//!
//! Part IDs are saved in layout files, so a published ID never changes.
//!
//! The person's own commands are parts too. They are not in the catalog, but
//! [`part`] finds them like any other.

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::own_command::MAX_COMMAND_NAME;

/// Kinds of device on the Performance page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DeviceKind {
    Cpu,
    Ram,
    Disk,
    Network,
    Gpu,
}

impl DeviceKind {
    pub const ALL: [Self; 5] = [Self::Cpu, Self::Ram, Self::Disk, Self::Network, Self::Gpu];
}

/// Pages whose contents can be customized. Their names match the tab IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Processes,
    Performance,
    Details,
    Services,
    StartupApps,
    Users,
}

impl Page {
    pub const ALL: [Self; 6] = [
        Self::Processes,
        Self::Performance,
        Self::Details,
        Self::Services,
        Self::StartupApps,
        Self::Users,
    ];

    /// ID of this page's tab.
    pub const fn tab(self) -> &'static str {
        match self {
            Self::Processes => "processes",
            Self::Performance => "performance",
            Self::Details => "details",
            Self::Services => "services",
            Self::StartupApps => "startup_apps",
            Self::Users => "users",
        }
    }
}

/// Where a part lives. Parts only move within their own area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Area {
    Tabs,
    /// Processes table.
    Columns,
    /// Processes toolbar.
    Toolbar,
    /// Processes right-click menu.
    Menu,
    /// Extras around the tabs, such as the logo.
    Bar,
    DetailsColumns,
    DetailsToolbar,
    DetailsMenu,
    ServicesColumns,
    ServicesToolbar,
    StartupColumns,
    StartupToolbar,
    UsersColumns,
    UsersToolbar,
    PerformanceToolbar,
    /// Large blocks of a device page, from top to bottom.
    Sections(DeviceKind),
    /// Small graphs under the main one.
    Graphs(DeviceKind),
    /// Labelled values under the graphs.
    Numbers(DeviceKind),
}

impl Area {
    pub const ALL: [Self; 28] = [
        Self::Tabs,
        Self::Columns,
        Self::Toolbar,
        Self::Menu,
        Self::Bar,
        Self::DetailsColumns,
        Self::DetailsToolbar,
        Self::DetailsMenu,
        Self::ServicesColumns,
        Self::ServicesToolbar,
        Self::StartupColumns,
        Self::StartupToolbar,
        Self::UsersColumns,
        Self::UsersToolbar,
        Self::PerformanceToolbar,
        Self::Sections(DeviceKind::Cpu),
        Self::Sections(DeviceKind::Ram),
        Self::Sections(DeviceKind::Disk),
        Self::Sections(DeviceKind::Network),
        Self::Sections(DeviceKind::Gpu),
        Self::Graphs(DeviceKind::Disk),
        Self::Graphs(DeviceKind::Network),
        Self::Graphs(DeviceKind::Gpu),
        Self::Numbers(DeviceKind::Cpu),
        Self::Numbers(DeviceKind::Ram),
        Self::Numbers(DeviceKind::Disk),
        Self::Numbers(DeviceKind::Network),
        Self::Numbers(DeviceKind::Gpu),
    ];

    /// Name used in layout files. A published key never changes.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Tabs => "tabs",
            Self::Columns => "columns",
            Self::Toolbar => "toolbar",
            Self::Menu => "menu",
            Self::Bar => "bar",
            Self::DetailsColumns => "details_columns",
            Self::DetailsToolbar => "details_toolbar",
            Self::DetailsMenu => "details_menu",
            Self::ServicesColumns => "services_columns",
            Self::ServicesToolbar => "services_toolbar",
            Self::StartupColumns => "startup_columns",
            Self::StartupToolbar => "startup_toolbar",
            Self::UsersColumns => "users_columns",
            Self::UsersToolbar => "users_toolbar",
            Self::PerformanceToolbar => "performance_toolbar",
            Self::Sections(DeviceKind::Cpu) => "cpu_sections",
            Self::Sections(DeviceKind::Ram) => "ram_sections",
            Self::Sections(DeviceKind::Disk) => "disk_sections",
            Self::Sections(DeviceKind::Network) => "network_sections",
            Self::Sections(DeviceKind::Gpu) => "gpu_sections",
            // CPU and RAM have one extra graph each, which is a section.
            Self::Graphs(DeviceKind::Cpu) => "cpu_graphs",
            Self::Graphs(DeviceKind::Ram) => "ram_graphs",
            Self::Graphs(DeviceKind::Disk) => "disk_graphs",
            Self::Graphs(DeviceKind::Network) => "network_graphs",
            Self::Graphs(DeviceKind::Gpu) => "gpu_graphs",
            Self::Numbers(DeviceKind::Cpu) => "cpu_numbers",
            Self::Numbers(DeviceKind::Ram) => "ram_numbers",
            Self::Numbers(DeviceKind::Disk) => "disk_numbers",
            Self::Numbers(DeviceKind::Network) => "network_numbers",
            Self::Numbers(DeviceKind::Gpu) => "gpu_numbers",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|area| area.key() == key)
    }

    /// The kind of device this area describes, on the Performance page.
    pub const fn device_kind(self) -> Option<DeviceKind> {
        match self {
            Self::Sections(kind) | Self::Graphs(kind) | Self::Numbers(kind) => Some(kind),
            _ => None,
        }
    }

    /// The page this area is on. Tabs and their extras are on every page.
    pub const fn page(self) -> Option<Page> {
        match self {
            Self::Tabs | Self::Bar => None,
            Self::Columns | Self::Toolbar | Self::Menu => Some(Page::Processes),
            Self::DetailsColumns | Self::DetailsToolbar | Self::DetailsMenu => Some(Page::Details),
            Self::ServicesColumns | Self::ServicesToolbar => Some(Page::Services),
            Self::StartupColumns | Self::StartupToolbar => Some(Page::StartupApps),
            Self::UsersColumns | Self::UsersToolbar => Some(Page::Users),
            Self::PerformanceToolbar | Self::Sections(_) | Self::Graphs(_) | Self::Numbers(_) => {
                Some(Page::Performance)
            }
        }
    }
}

/// Layouts that ship with Oxet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltIn {
    Full,
    Simple,
    Gaming,
}

impl BuiltIn {
    pub const ALL: [Self; 3] = [Self::Full, Self::Simple, Self::Gaming];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Simple => "simple",
            Self::Gaming => "gaming",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Full => "Full",
            Self::Simple => "Simple",
            Self::Gaming => "Gaming",
        }
    }
}

/// Optional data a part needs. The process list, names, CPU, disk, and full
/// working set are always collected and have no flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DataNeeds(u32);

impl DataNeeds {
    pub const NONE: Self = Self(0);
    pub const SERVICES: Self = Self(1);
    pub const PROCESS_NETWORK: Self = Self(1 << 1);
    pub const GPU: Self = Self(1 << 2);
    pub const PRIVATE_RAM: Self = Self(1 << 3);
    pub const DETAILS: Self = Self(1 << 4);
    pub const COMMAND_LINE: Self = Self(1 << 5);
    pub const POWER: Self = Self(1 << 6);
    pub const ISOLATION: Self = Self(1 << 7);
    pub const STARTUP_APPS: Self = Self(1 << 8);
    pub const USERS: Self = Self(1 << 9);
    pub const ALL: Self = Self((1 << 10) - 1);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Unknown bits are dropped.
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits & Self::ALL.0)
    }
}

/// One customizable interface part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartSpec {
    pub id: &'static str,
    pub area: Area,
    pub label: &'static str,
    /// One plain sentence about what it shows or does.
    pub about: &'static str,
    pub needs: DataNeeds,
    /// Built-in layouts that include this part.
    pub built_ins: &'static [BuiltIn],
    /// Catalog revision that introduced this part.
    pub since: u32,
}

/// Increase this when adding parts, and use the new value as their `since`.
pub const CATALOG_REVISION: u32 = 10;

const FULL: &[BuiltIn] = &[BuiltIn::Full];
const FULL_GAMING: &[BuiltIn] = &[BuiltIn::Full, BuiltIn::Gaming];
const EVERY: &[BuiltIn] = &BuiltIn::ALL;
const NOWHERE: &[BuiltIn] = &[];

const fn spec(
    since: u32,
    area: Area,
    id: &'static str,
    label: &'static str,
    about: &'static str,
    built_ins: &'static [BuiltIn],
    needs: DataNeeds,
) -> PartSpec {
    PartSpec {
        id,
        area,
        label,
        about,
        needs,
        built_ins,
        since,
    }
}

/// Catalog order is the default order of parts within an area.
static CATALOG: &[PartSpec] = &[
    spec(
        1,
        Area::Tabs,
        "processes",
        "Processes",
        "Running apps and processes.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Tabs,
        "performance",
        "Performance",
        "Live graphs of the CPU, RAM, disks, network and GPU.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Tabs,
        "details",
        "Details",
        "Every process with technical columns.",
        FULL,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Tabs,
        "services",
        "Services",
        "Windows services.",
        FULL,
        DataNeeds::SERVICES,
    ),
    spec(
        8,
        Area::Tabs,
        "startup_apps",
        "Startup apps",
        "Apps that start with Windows.",
        FULL,
        DataNeeds::STARTUP_APPS,
    ),
    spec(
        9,
        Area::Tabs,
        "users",
        "Users",
        "Signed-in users and their processes.",
        FULL,
        DataNeeds::USERS,
    ),
    spec(
        1,
        Area::Columns,
        "name",
        "Name",
        "The program's own name.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Columns,
        "status",
        "Status",
        "Shows when Efficiency mode is on.",
        FULL,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Columns,
        "publisher",
        "Publisher",
        "The company that made the program.",
        FULL,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Columns,
        "pid",
        "PID",
        "The number Windows gives a process.",
        FULL,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Columns,
        "cpu",
        "CPU",
        "How much of the processor is used.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Columns,
        "ram",
        "RAM",
        "Memory only this process uses.",
        EVERY,
        DataNeeds::PRIVATE_RAM,
    ),
    spec(
        1,
        Area::Columns,
        "disk",
        "Disk",
        "How fast it reads and writes.",
        FULL,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Columns,
        "network",
        "Network",
        "How fast it sends and receives. Has its own switch in Settings.",
        FULL,
        DataNeeds::PROCESS_NETWORK,
    ),
    spec(
        1,
        Area::Columns,
        "gpu",
        "GPU",
        "How much of the graphics card is used.",
        FULL_GAMING,
        DataNeeds::GPU,
    ),
    spec(
        5,
        Area::Columns,
        "gpu_engine",
        "GPU engine",
        "Which graphics card and engine it uses, such as GPU 0 - 3D.",
        NOWHERE,
        DataNeeds::GPU,
    ),
    spec(
        6,
        Area::Columns,
        "power",
        "Power",
        "Estimated CPU power in watts (~), from the CPU energy meter when available.",
        NOWHERE,
        DataNeeds::POWER,
    ),
    spec(
        6,
        Area::Columns,
        "power_usage",
        "Power usage",
        "Estimated current power draw from CPU, GPU and disk.",
        NOWHERE,
        DataNeeds::GPU,
    ),
    spec(
        6,
        Area::Columns,
        "power_usage_trend",
        "Power usage trend",
        "Estimated power draw over the last 2 minutes.",
        NOWHERE,
        DataNeeds::GPU,
    ),
    spec(
        7,
        Area::Columns,
        "isolation",
        "Isolation",
        "How Windows isolates the process from the rest of the system.",
        NOWHERE,
        DataNeeds::ISOLATION,
    ),
    spec(
        1,
        Area::Columns,
        "process_name",
        "Process name",
        "The name of the program file.",
        NOWHERE,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Columns,
        "command_line",
        "Command line",
        "The full command that started it. Can contain passwords.",
        NOWHERE,
        DataNeeds::COMMAND_LINE,
    ),
    spec(
        1,
        Area::Columns,
        "ram_full",
        "RAM (full)",
        "All memory in use, including memory shared with others.",
        NOWHERE,
        DataNeeds::NONE,
    ),
    spec(
        4,
        Area::Columns,
        "ram_both",
        "RAM (private/full)",
        "Memory only this process uses, then all of it with shared memory.",
        NOWHERE,
        DataNeeds::PRIVATE_RAM,
    ),
    spec(
        1,
        Area::Toolbar,
        "search",
        "Search",
        "Finds processes by name, publisher or PID.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Toolbar,
        "run",
        "Run new task",
        "Starts a program.",
        FULL,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Toolbar,
        "end",
        "End task",
        "Closes the selected process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Toolbar,
        "efficiency",
        "Efficiency mode",
        "Makes the selected process use less power.",
        FULL_GAMING,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Toolbar,
        "pause",
        "Pause",
        "Stops the numbers from updating.",
        FULL,
        DataNeeds::NONE,
    ),
    spec(
        10,
        Area::Toolbar,
        "preview",
        "Preview pane",
        "Shows live graphs and quick actions for the selected process.",
        FULL,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Toolbar,
        "network_activate",
        "Network: activate",
        "Turns on network use per app. Goes away once it is on.",
        FULL,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Menu,
        "expand",
        "Expand/Collapse",
        "Shows or hides the processes in a group.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Menu,
        "end",
        "End task",
        "Closes the process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Menu,
        "end_tree",
        "End process tree",
        "Closes the process and everything it started.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Menu,
        "efficiency",
        "Efficiency mode",
        "Makes the process use less power.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        4,
        Area::Menu,
        "priority",
        "Priority",
        "Gives the process more or less processor time than others.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Menu,
        "details",
        "Details",
        "Shows everything known about the process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Menu,
        "open_in_details",
        "Open in Details",
        "Goes to the process in Details.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        4,
        Area::Menu,
        "select_parent",
        "Select parent",
        "Goes to the process that started it.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Menu,
        "open_location",
        "Open file location",
        "Shows the program file in File Explorer.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        1,
        Area::Menu,
        "copy_details",
        "Copy details",
        "Copies everything known about the process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        3,
        Area::Menu,
        "group_by",
        "Group by",
        "Chooses the headings: type, name, publisher, what started what, or none.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Bar,
        "logo",
        "Logo",
        "The Oxet logo and name.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Bar,
        "label",
        "Heading",
        "The word above the tabs in a wide sidebar.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Bar,
        "hints",
        "Shortcut hints",
        "Keyboard shortcuts, shown in a wide sidebar.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "name",
        "Name",
        "The name of the program file.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "pid",
        "PID",
        "The number Windows gives a process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "status",
        "Status",
        "Whether the process is running or suspended.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "user",
        "User name",
        "The account the process runs as.",
        EVERY,
        DataNeeds::DETAILS,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "cpu",
        "CPU",
        "How much of the processor is used.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "ram",
        "RAM",
        "Memory only this process uses.",
        EVERY,
        DataNeeds::PRIVATE_RAM,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "commit",
        "Commit size",
        "Memory Windows has promised to the process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "paged_pool",
        "Paged pool",
        "Windows memory used for the process that can move to disk.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "nonpaged_pool",
        "NP pool",
        "Windows memory used for the process that stays in RAM.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "priority",
        "Priority",
        "How eagerly Windows gives it processor time.",
        EVERY,
        DataNeeds::DETAILS,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "cpu_time",
        "CPU time",
        "Processor time used since it started.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "threads",
        "Threads",
        "How many things it can do at once.",
        EVERY,
        DataNeeds::DETAILS,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "handles",
        "Handles",
        "Files and other objects it has open.",
        EVERY,
        DataNeeds::DETAILS,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "platform",
        "Platform",
        "64-bit or 32-bit.",
        EVERY,
        DataNeeds::DETAILS,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "architecture",
        "Architecture",
        "The kind of processor it was built for.",
        EVERY,
        DataNeeds::DETAILS,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "start_time",
        "Start time",
        "When the process started.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "path",
        "Path",
        "Where the program file is.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsColumns,
        "command_line",
        "Command line",
        "The full command that started it. Can contain passwords.",
        EVERY,
        DataNeeds::COMMAND_LINE,
    ),
    spec(
        2,
        Area::DetailsToolbar,
        "search",
        "Search",
        "Finds processes by name, PID, path and more.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsToolbar,
        "count",
        "Process count",
        "How many processes are listed.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsMenu,
        "end",
        "End task",
        "Closes the process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsMenu,
        "end_tree",
        "End process tree",
        "Closes the process and everything it started.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsMenu,
        "efficiency",
        "Efficiency mode",
        "Makes the process use less power.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        4,
        Area::DetailsMenu,
        "priority",
        "Priority",
        "Gives the process more or less processor time than others.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsMenu,
        "details",
        "Details",
        "Shows everything known about the process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsMenu,
        "open_in_details",
        "Open in Details",
        "Clears the search and keeps the process selected.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        4,
        Area::DetailsMenu,
        "select_parent",
        "Select parent",
        "Goes to the process that started it.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsMenu,
        "open_location",
        "Open file location",
        "Shows the program file in File Explorer.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::DetailsMenu,
        "copy_details",
        "Copy details",
        "Copies everything known about the process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::ServicesColumns,
        "name",
        "Name",
        "The service's name.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::ServicesColumns,
        "pid",
        "PID",
        "The process the service runs in.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::ServicesColumns,
        "description",
        "Description",
        "What the service does.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::ServicesColumns,
        "status",
        "Status",
        "Whether the service is running.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::ServicesColumns,
        "group",
        "Group",
        "The group the service starts with.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::ServicesToolbar,
        "search",
        "Search",
        "Finds services by name, description and more.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::ServicesToolbar,
        "start",
        "Start",
        "Starts the selected service.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::ServicesToolbar,
        "stop",
        "Stop",
        "Stops the selected service.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::ServicesToolbar,
        "restart",
        "Restart",
        "Stops the selected service and starts it again.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::ServicesToolbar,
        "open",
        "Open Services",
        "Opens the Windows Services app.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        8,
        Area::StartupColumns,
        "name",
        "Name",
        "The startup app's name.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        8,
        Area::StartupColumns,
        "publisher",
        "Publisher",
        "The company named in the program file.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        8,
        Area::StartupColumns,
        "status",
        "Status",
        "Whether it starts with Windows.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        8,
        Area::StartupColumns,
        "source",
        "Location",
        "Where Windows launches it from.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        8,
        Area::StartupColumns,
        "command",
        "Command",
        "The command or file Windows runs at sign-in.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        8,
        Area::StartupToolbar,
        "search",
        "Search",
        "Finds startup apps by name, publisher, status, location or command.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        8,
        Area::StartupToolbar,
        "enable",
        "Enable",
        "Lets the selected app start with Windows.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        8,
        Area::StartupToolbar,
        "disable",
        "Disable",
        "Stops the selected app from starting with Windows.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        8,
        Area::StartupToolbar,
        "open_location",
        "Open file location",
        "Opens the folder of the selected startup app.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        9,
        Area::UsersColumns,
        "name",
        "User",
        "The signed-in user or process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        9,
        Area::UsersColumns,
        "session_id",
        "ID",
        "The Windows session number.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        9,
        Area::UsersColumns,
        "status",
        "Status",
        "Whether the session is active or disconnected.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        9,
        Area::UsersColumns,
        "client",
        "Client",
        "Console or remote computer name.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        9,
        Area::UsersColumns,
        "cpu",
        "CPU",
        "Processor use of this user or process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        9,
        Area::UsersColumns,
        "ram",
        "RAM",
        "Private memory used by this user or process.",
        EVERY,
        DataNeeds::PRIVATE_RAM,
    ),
    spec(
        9,
        Area::UsersColumns,
        "disk",
        "Disk",
        "Disk activity of this user or process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        9,
        Area::UsersColumns,
        "network",
        "Network",
        "Network throughput of this user or process.",
        EVERY,
        DataNeeds::PROCESS_NETWORK,
    ),
    spec(
        9,
        Area::UsersColumns,
        "gpu",
        "GPU",
        "Graphics card use of this user or process.",
        EVERY,
        DataNeeds::GPU,
    ),
    spec(
        9,
        Area::UsersToolbar,
        "search",
        "Search",
        "Finds users and their processes.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        9,
        Area::UsersToolbar,
        "disconnect",
        "Disconnect",
        "Disconnects the selected user session without closing its apps.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        9,
        Area::UsersToolbar,
        "sign_out",
        "Sign out",
        "Signs out the selected user session and closes all its apps.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        9,
        Area::UsersToolbar,
        "end",
        "End task",
        "Ends the selected process.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::PerformanceToolbar,
        "tab_view",
        "Tab view",
        "Shows one device at a time.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::PerformanceToolbar,
        "view_all",
        "View all",
        "Shows every device at once.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::PerformanceToolbar,
        "all_adapters",
        "Show all adapters",
        "Also lists network adapters that are normally left out.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::PerformanceToolbar,
        "pause",
        "Pause",
        "Stops the graphs from updating.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Cpu),
        "heading",
        "Heading",
        "The device's name and current use.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Cpu),
        "main_graph",
        "Main graph",
        "Use over the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Cpu),
        "cores",
        "Core graphs",
        "One small graph per processor core.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Cpu),
        "numbers",
        "Numbers",
        "The labelled values.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Ram),
        "heading",
        "Heading",
        "The device's name and current use.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Ram),
        "main_graph",
        "Main graph",
        "Use over the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Ram),
        "usage_bar",
        "Usage bar",
        "How the RAM is divided.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Ram),
        "numbers",
        "Numbers",
        "The labelled values.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Disk),
        "heading",
        "Heading",
        "The device's name and current use.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Disk),
        "main_graph",
        "Main graph",
        "Use over the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Disk),
        "extra_graphs",
        "Extra graphs",
        "The small graphs.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Disk),
        "numbers",
        "Numbers",
        "The labelled values.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Network),
        "heading",
        "Heading",
        "The device's name and current use.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Network),
        "main_graph",
        "Main graph",
        "Use over the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Network),
        "extra_graphs",
        "Extra graphs",
        "The small graphs.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Network),
        "numbers",
        "Numbers",
        "The labelled values.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Gpu),
        "heading",
        "Heading",
        "The device's name and current use.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Gpu),
        "main_graph",
        "Main graph",
        "Use over the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Gpu),
        "extra_graphs",
        "Extra graphs",
        "The small graphs.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Sections(DeviceKind::Gpu),
        "numbers",
        "Numbers",
        "The labelled values.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Graphs(DeviceKind::Disk),
        "read",
        "Read",
        "Read speed over time.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Graphs(DeviceKind::Disk),
        "write",
        "Write",
        "Write speed over time.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Graphs(DeviceKind::Network),
        "send",
        "Send",
        "Upload speed over time.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Graphs(DeviceKind::Network),
        "receive",
        "Receive",
        "Download speed over time.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Graphs(DeviceKind::Gpu),
        "dedicated",
        "Dedicated GPU RAM",
        "Use of the graphics card's own memory over time.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Graphs(DeviceKind::Gpu),
        "shared",
        "Shared GPU RAM",
        "Use of normal RAM by the graphics card over time.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "utilization",
        "Utilization",
        "How much of the processor is used.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "speed",
        "Speed",
        "The current speed.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "base_speed",
        "Base speed",
        "The speed the processor is sold at.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "sockets",
        "Sockets",
        "How many processors are installed.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "cores",
        "Cores",
        "How many cores the processor has.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "logical_processors",
        "Logical processors",
        "How many threads the processor can run at once.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "virtualization",
        "Virtualization",
        "Whether virtual machines are supported and on.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "processes",
        "Processes",
        "How many processes are running.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "threads",
        "Threads",
        "How many threads are running.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "handles",
        "Handles",
        "How many objects programs have open.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "uptime",
        "Up time",
        "How long Windows has been running.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "peak",
        "Peak (60 samples)",
        "The highest value in the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Cpu),
        "average",
        "Average (60 samples)",
        "The average of the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Ram),
        "in_use",
        "In use",
        "RAM in use, out of all RAM.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Ram),
        "available",
        "Available",
        "RAM that programs can still use.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Ram),
        "committed",
        "Committed",
        "Memory promised to programs, out of the limit.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Ram),
        "commit_charge",
        "Commit charge",
        "Promised memory as a percentage of the limit.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Ram),
        "cached",
        "Cached",
        "Files kept in RAM to open faster.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Ram),
        "modified",
        "Modified",
        "RAM waiting to be written to disk.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Ram),
        "standby",
        "Standby",
        "Cached RAM that can be freed right away.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Ram),
        "peak",
        "Peak (60 samples)",
        "The highest value in the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Ram),
        "average",
        "Average (60 samples)",
        "The average of the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Disk),
        "active_time",
        "Active time",
        "How busy the disk is.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Disk),
        "capacity",
        "Capacity",
        "How big the disk is.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Disk),
        "free_space",
        "Free space",
        "How much is still free.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Disk),
        "model",
        "Model",
        "The disk's model name.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Disk),
        "type",
        "Type",
        "SSD or HDD, and how it is connected.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Disk),
        "read",
        "Read",
        "Current read speed.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Disk),
        "write",
        "Write",
        "Current write speed.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Disk),
        "peak",
        "Peak (60 samples)",
        "The highest value in the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Disk),
        "average",
        "Average (60 samples)",
        "The average of the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Network),
        "send",
        "Send",
        "Current upload speed.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Network),
        "receive",
        "Receive",
        "Current download speed.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Network),
        "link_speed",
        "Link speed",
        "The fastest speed of the connection.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Network),
        "adapter",
        "Adapter",
        "The adapter's name.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Network),
        "status",
        "Status",
        "Whether the adapter is connected.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Network),
        "utilization",
        "Utilization",
        "How much of the connection is used.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Network),
        "peak",
        "Peak (60 samples)",
        "The highest value in the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Network),
        "average",
        "Average (60 samples)",
        "The average of the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Gpu),
        "utilization",
        "Utilization",
        "How much of the graphics card is used.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Gpu),
        "dedicated",
        "Dedicated RAM",
        "The graphics card's own memory in use.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Gpu),
        "shared",
        "Shared RAM",
        "Normal RAM used by the graphics card.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Gpu),
        "driver",
        "Driver",
        "The driver version.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Gpu),
        "adapter",
        "Adapter",
        "The graphics card's name.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Gpu),
        "peak",
        "Peak (60 samples)",
        "The highest value in the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        2,
        Area::Numbers(DeviceKind::Gpu),
        "average",
        "Average (60 samples)",
        "The average of the last 60 samples.",
        EVERY,
        DataNeeds::NONE,
    ),
];

pub fn catalog() -> &'static [PartSpec] {
    CATALOG
}

/// Areas that can show the person's own commands.
pub const COMMAND_AREAS: [Area; 4] = [
    Area::Menu,
    Area::DetailsMenu,
    Area::Toolbar,
    Area::DetailsToolbar,
];

const OWN_PREFIX: &str = "command:";

thread_local! {
    /// The person's own commands, by command ID. Only the interface thread
    /// works with layouts, so this belongs to a thread.
    static OWN_PARTS: RefCell<BTreeMap<String, &'static [PartSpec]>> = const { RefCell::new(BTreeMap::new()) };
}

/// Part ID of an own command, as saved in layouts.
pub fn own_part_id(command: &str) -> String {
    format!("{OWN_PREFIX}{command}")
}

/// Command ID behind a part, if it is an own command.
pub fn own_command_id(part: &str) -> Option<&str> {
    part.strip_prefix(OWN_PREFIX)
}

/// Make an own command available as a part, or give it a new name.
///
/// Parts are used everywhere as `&'static`, so each name a command has had is
/// kept until Oxet closes. That is well under 1 KB.
pub fn set_own_part(command: &str, name: &str) {
    let label: String = crate::model::one_line(name)
        .trim()
        .chars()
        .take(MAX_COMMAND_NAME)
        .collect();
    OWN_PARTS.with_borrow_mut(|parts| {
        if parts
            .get(command)
            .is_some_and(|known| known[0].label == label)
        {
            return;
        }
        let id: &'static str = own_part_id(command).leak();
        let label: &'static str = label.leak();
        let specs = COMMAND_AREAS.map(|area| {
            spec(
                0,
                area,
                id,
                label,
                "One of your own commands.",
                NOWHERE,
                DataNeeds::NONE,
            )
        });
        parts.insert(command.to_string(), Box::leak(Box::new(specs)));
    });
}

pub fn forget_own_part(command: &str) {
    OWN_PARTS.with_borrow_mut(|parts| parts.remove(command));
}

/// Own commands an area can show, by name.
pub fn own_parts(area: Area) -> Vec<&'static PartSpec> {
    let mut own: Vec<&'static PartSpec> = OWN_PARTS.with_borrow(|parts| {
        parts
            .values()
            .filter_map(|specs| specs.iter().find(|part| part.area == area))
            .collect()
    });
    own.sort_by_key(|part| (part.label.to_lowercase(), part.id));
    own
}

pub fn part(area: Area, id: &str) -> Option<&'static PartSpec> {
    if let Some(command) = own_command_id(id) {
        return OWN_PARTS.with_borrow(|parts| {
            let specs: &'static [PartSpec] = parts.get(command)?;
            specs.iter().find(|part| part.area == area)
        });
    }
    CATALOG
        .iter()
        .find(|part| part.area == area && part.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_within_an_area() {
        let ids: HashSet<(Area, &str)> = catalog().iter().map(|p| (p.area, p.id)).collect();
        assert_eq!(ids.len(), catalog().len());
    }

    #[test]
    fn every_part_has_a_label_and_a_description() {
        for part in catalog() {
            assert!(!part.label.is_empty(), "{:?} {}", part.area, part.id);
            assert!(part.about.ends_with('.'), "{:?} {}", part.area, part.id);
        }
    }

    #[test]
    fn area_keys_round_trip_and_every_part_is_in_a_listed_area() {
        for area in Area::ALL {
            assert_eq!(Area::from_key(area.key()), Some(area));
            assert!(catalog().iter().any(|part| part.area == area), "{area:?}");
        }
        assert!(catalog().iter().all(|part| Area::ALL.contains(&part.area)));
        assert_eq!(Area::from_key("future"), None);
    }

    #[test]
    fn process_name_command_line_and_full_ram_are_in_no_built_in() {
        for id in [
            "gpu_engine",
            "power",
            "power_usage",
            "power_usage_trend",
            "isolation",
            "process_name",
            "command_line",
            "ram_full",
            "ram_both",
        ] {
            assert!(part(Area::Columns, id).unwrap().built_ins.is_empty());
        }
    }

    #[test]
    fn needs_combine_and_round_trip() {
        let needs = DataNeeds::GPU.union(DataNeeds::SERVICES);
        assert!(needs.contains(DataNeeds::GPU));
        assert!(!needs.contains(DataNeeds::DETAILS));
        assert_eq!(DataNeeds::from_bits(needs.bits()), needs);
        assert_eq!(DataNeeds::from_bits(u32::MAX), DataNeeds::ALL);
    }
}
