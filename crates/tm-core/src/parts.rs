//! Catalog of every interface part a layout can show, hide, or move.
//!
//! Part IDs are saved in layout files, so a published ID never changes.

/// Where a part lives. Parts only move within their own area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Area {
    Tabs,
    Columns,
    Toolbar,
    Menu,
}

impl Area {
    pub const ALL: [Self; 4] = [Self::Tabs, Self::Columns, Self::Toolbar, Self::Menu];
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
    pub const ALL: Self = Self((1 << 6) - 1);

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
    pub needs: DataNeeds,
    /// Built-in layouts that include this part.
    pub built_ins: &'static [BuiltIn],
    /// Catalog revision that introduced this part.
    pub since: u32,
}

/// Increase this when adding parts, and use the new value as their `since`.
pub const CATALOG_REVISION: u32 = 1;

const FULL: &[BuiltIn] = &[BuiltIn::Full];
const FULL_GAMING: &[BuiltIn] = &[BuiltIn::Full, BuiltIn::Gaming];
const EVERY: &[BuiltIn] = &BuiltIn::ALL;
const NOWHERE: &[BuiltIn] = &[];

const fn spec(
    area: Area,
    id: &'static str,
    label: &'static str,
    built_ins: &'static [BuiltIn],
    needs: DataNeeds,
) -> PartSpec {
    PartSpec {
        id,
        area,
        label,
        needs,
        built_ins,
        since: 1,
    }
}

const DETAILS_TAB_NEEDS: DataNeeds = DataNeeds::DETAILS
    .union(DataNeeds::PRIVATE_RAM)
    .union(DataNeeds::GPU)
    .union(DataNeeds::COMMAND_LINE);

/// Catalog order is the default order of parts within an area.
static CATALOG: &[PartSpec] = &[
    spec(Area::Tabs, "processes", "Processes", EVERY, DataNeeds::NONE),
    spec(
        Area::Tabs,
        "performance",
        "Performance",
        EVERY,
        DataNeeds::GPU,
    ),
    spec(Area::Tabs, "details", "Details", FULL, DETAILS_TAB_NEEDS),
    spec(
        Area::Tabs,
        "services",
        "Services",
        FULL,
        DataNeeds::SERVICES,
    ),
    spec(Area::Columns, "name", "Name", EVERY, DataNeeds::NONE),
    spec(Area::Columns, "status", "Status", FULL, DataNeeds::NONE),
    spec(
        Area::Columns,
        "publisher",
        "Publisher",
        FULL,
        DataNeeds::NONE,
    ),
    spec(Area::Columns, "pid", "PID", FULL, DataNeeds::NONE),
    spec(Area::Columns, "cpu", "CPU", EVERY, DataNeeds::NONE),
    spec(Area::Columns, "ram", "RAM", EVERY, DataNeeds::PRIVATE_RAM),
    spec(Area::Columns, "disk", "Disk", FULL, DataNeeds::NONE),
    spec(
        Area::Columns,
        "network",
        "Network",
        FULL,
        DataNeeds::PROCESS_NETWORK,
    ),
    spec(Area::Columns, "gpu", "GPU", FULL_GAMING, DataNeeds::GPU),
    spec(
        Area::Columns,
        "process_name",
        "Process name",
        NOWHERE,
        DataNeeds::NONE,
    ),
    spec(
        Area::Columns,
        "command_line",
        "Command line",
        NOWHERE,
        DataNeeds::COMMAND_LINE,
    ),
    spec(
        Area::Columns,
        "ram_full",
        "RAM (full)",
        NOWHERE,
        DataNeeds::NONE,
    ),
    spec(Area::Toolbar, "search", "Search", EVERY, DataNeeds::NONE),
    spec(Area::Toolbar, "run", "Run new task", FULL, DataNeeds::NONE),
    spec(Area::Toolbar, "end", "End task", EVERY, DataNeeds::NONE),
    spec(
        Area::Toolbar,
        "efficiency",
        "Efficiency mode",
        FULL_GAMING,
        DataNeeds::NONE,
    ),
    spec(Area::Toolbar, "pause", "Pause", FULL, DataNeeds::NONE),
    spec(
        Area::Toolbar,
        "network_activate",
        "Network: activate",
        FULL,
        DataNeeds::NONE,
    ),
    spec(
        Area::Menu,
        "expand",
        "Expand/Collapse",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(Area::Menu, "end", "End task", EVERY, DataNeeds::NONE),
    spec(
        Area::Menu,
        "end_tree",
        "End process tree",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        Area::Menu,
        "efficiency",
        "Efficiency mode",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(Area::Menu, "details", "Details", EVERY, DataNeeds::NONE),
    spec(
        Area::Menu,
        "open_in_details",
        "Open in Details",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        Area::Menu,
        "open_location",
        "Open file location",
        EVERY,
        DataNeeds::NONE,
    ),
    spec(
        Area::Menu,
        "copy_details",
        "Copy details",
        EVERY,
        DataNeeds::NONE,
    ),
];

pub fn catalog() -> &'static [PartSpec] {
    CATALOG
}

pub fn part(area: Area, id: &str) -> Option<&'static PartSpec> {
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
    fn process_name_command_line_and_full_ram_are_in_no_built_in() {
        for id in ["process_name", "command_line", "ram_full"] {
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
