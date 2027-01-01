//! Named layouts: which parts are shown, in which order, and the rules for
//! editing them.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;

use crate::devices::{DeviceRef, DeviceSetup, GraphSize, PerformanceSetup, Scope};
use crate::parts::{
    Area, BuiltIn, CATALOG_REVISION, COMMAND_AREAS, DataNeeds, DeviceKind, Page, PartSpec, catalog,
    own_command_id, own_part_id, own_parts, part,
};
use crate::section::GroupBy;

/// Columns that tell rows apart. At least one always stays visible.
const IDENTITY_COLUMNS: [&str; 3] = ["name", "process_name", "pid"];
/// The same for Details, whose Name column is the process name.
const DETAILS_IDENTITY_COLUMNS: [&str; 2] = ["name", "pid"];
/// Columns that start with the highest value first.
const DESCENDING_COLUMNS: [&str; 7] = [
    "cpu", "ram", "ram_full", "ram_both", "disk", "network", "gpu",
];
const MAX_NAME_CHARS: usize = 30;
const NEW_LAYOUT_NAME: &str = "My layout";

/// Saved sort order, by column part ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSort {
    pub column: String,
    pub descending: bool,
}

impl SavedSort {
    fn natural(column: &str) -> Self {
        Self {
            column: column.to_string(),
            descending: DESCENDING_COLUMNS.contains(&column),
        }
    }
}

/// Edge of the window the tabs are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    /// Name used in layout files.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Top => "Top",
            Self::Bottom => "Bottom",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|side| side.id() == id)
    }

    /// Tabs stacked above each other, as in a sidebar.
    pub const fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabStyle {
    #[default]
    IconsAndText,
    Icons,
    Text,
}

impl TabStyle {
    pub const ALL: [Self; 3] = [Self::IconsAndText, Self::Icons, Self::Text];

    /// Name used in layout files.
    pub const fn id(self) -> &'static str {
        match self {
            Self::IconsAndText => "icons_and_text",
            Self::Icons => "icons",
            Self::Text => "text",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::IconsAndText => "Icons and text",
            Self::Icons => "Icons only",
            Self::Text => "Text only",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.id() == id)
    }
}

/// Where the tabs are and how they look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TabBar {
    pub side: Side,
    pub style: TabStyle,
}

/// What a layout shows. Part lists may hold IDs this version does not know;
/// they are ignored for display and kept for newer versions.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutContent {
    /// Shown parts of each area, in order. After loading, every area has a
    /// list; an empty one means the user hid everything in it.
    pub lists: BTreeMap<Area, Vec<String>>,
    /// Only widths the user changed. Hidden columns keep theirs.
    pub widths: BTreeMap<Area, BTreeMap<String, f32>>,
    pub name_auto_grow: bool,
    pub sort: SavedSort,
    pub group_by: GroupBy,
    pub details_sort: SavedSort,
    pub tab_bar: TabBar,
    pub performance: PerformanceSetup,
}

impl LayoutContent {
    pub fn built_in(which: BuiltIn) -> Self {
        Self::built_in_from(catalog(), which)
    }

    fn built_in_from(catalog: &[PartSpec], which: BuiltIn) -> Self {
        let ids = |area: Area| -> Vec<String> {
            catalog
                .iter()
                .filter(|part| part.area == area && part.built_ins.contains(&which))
                .map(|part| part.id.to_string())
                .collect()
        };
        let mut lists: BTreeMap<Area, Vec<String>> = Area::ALL
            .into_iter()
            .map(|area| (area, ids(area)))
            .collect();
        if which == BuiltIn::Gaming
            && let Some(columns) = lists.get_mut(&Area::Columns)
        {
            // Gaming puts GPU right after CPU.
            if let Some(gpu) = columns.iter().position(|id| id == "gpu") {
                let gpu = columns.remove(gpu);
                let after_cpu = columns
                    .iter()
                    .position(|id| id == "cpu")
                    .map_or(columns.len(), |cpu| cpu + 1);
                columns.insert(after_cpu, gpu);
            }
        }
        Self {
            lists,
            widths: BTreeMap::new(),
            name_auto_grow: true,
            sort: SavedSort::natural("cpu"),
            group_by: GroupBy::default(),
            details_sort: SavedSort::natural("name"),
            tab_bar: TabBar::default(),
            performance: PerformanceSetup::default(),
        }
    }

    pub fn parts(&self, area: Area) -> &[String] {
        self.lists.get(&area).map_or(&[], Vec::as_slice)
    }

    fn parts_mut(&mut self, area: Area) -> &mut Vec<String> {
        self.lists.entry(area).or_default()
    }

    /// Parts of an area as one device shows them.
    pub fn parts_for(&self, area: Area, scope: &Scope) -> &[String] {
        match scope {
            Scope::Shared => self.parts(area),
            Scope::Device(id) => self
                .performance
                .own
                .get(id)
                .and_then(|setup| setup.lists.get(&area))
                .map_or_else(|| self.parts(area), Vec::as_slice),
        }
    }

    pub fn visible_for(&self, area: Area, scope: &Scope) -> Vec<&'static PartSpec> {
        self.parts_for(area, scope)
            .iter()
            .filter_map(|id| part(area, id))
            .collect()
    }

    pub fn shows_for(&self, area: Area, id: &str, scope: &Scope) -> bool {
        self.visible_for(area, scope)
            .iter()
            .any(|part| part.id == id)
    }

    pub fn graph_size(&self, kind: DeviceKind, scope: &Scope) -> GraphSize {
        let own = match scope {
            Scope::Shared => None,
            Scope::Device(id) => self.performance.own.get(id),
        };
        own.map(|setup| setup.graph_size)
            .or_else(|| self.performance.graph_size.get(&kind).copied())
            .unwrap_or_default()
    }

    /// List to edit. The first change to a single device copies the shared
    /// setup, which it no longer follows from then on.
    fn list_mut(&mut self, area: Area, scope: &Scope) -> &mut Vec<String> {
        let (Scope::Device(id), Some(kind)) = (scope, area.device_kind()) else {
            return self.parts_mut(area);
        };
        self.separate(id, kind).lists.entry(area).or_default()
    }

    fn separate(&mut self, id: &str, kind: DeviceKind) -> &mut DeviceSetup {
        let shared = DeviceSetup {
            lists: kind
                .areas()
                .into_iter()
                // The CPU and RAM have no small graphs.
                .filter(|area| Area::ALL.contains(area))
                .map(|area| (area, self.parts(area).to_vec()))
                .collect(),
            graph_size: self.graph_size(kind, &Scope::Shared),
        };
        self.performance.own.entry(id.to_string()).or_insert(shared)
    }

    /// Width the user chose for a column, if any.
    pub fn width(&self, area: Area, column: &str) -> Option<f32> {
        self.widths.get(&area)?.get(column).copied()
    }

    /// Known parts, in display order.
    pub fn visible(&self, area: Area) -> Vec<&'static PartSpec> {
        self.parts(area)
            .iter()
            .filter_map(|id| part(area, id))
            .collect()
    }

    pub fn shows(&self, area: Area, id: &str) -> bool {
        part(area, id).is_some() && self.parts(area).iter().any(|shown| shown == id)
    }

    /// Everything this layout hides, in catalog order: first what is hidden
    /// for all, then what single devices hide on their own.
    pub fn hidden_parts(&self) -> Vec<HiddenPart> {
        let hidden_in = |scope: &Scope, area: Area| -> Vec<HiddenPart> {
            catalog()
                .iter()
                .filter(|part| part.area == area && !self.shows_for(area, part.id, scope))
                .map(|part| HiddenPart {
                    part,
                    scope: scope.clone(),
                })
                .collect()
        };
        let shared = Area::ALL
            .into_iter()
            .flat_map(|area| hidden_in(&Scope::Shared, area));
        let own = self.performance.own.iter().flat_map(|(id, setup)| {
            let scope = Scope::Device(id.clone());
            setup
                .lists
                .keys()
                .flat_map(|area| hidden_in(&scope, *area))
                .collect::<Vec<_>>()
        });
        // A command is only listed when it is nowhere to be found.
        let commands = own_parts(Area::Menu)
            .into_iter()
            .filter(|part| {
                !COMMAND_AREAS
                    .into_iter()
                    .any(|area| self.shows(area, part.id))
            })
            .map(|part| HiddenPart {
                part,
                scope: Scope::Shared,
            });
        shared.chain(own).chain(commands).collect()
    }

    /// Data this layout can put on screen. A tab counts even when it is not
    /// the open one, so its graphs keep their history.
    pub fn needs(&self) -> DataNeeds {
        let mut parts = self.visible(Area::Tabs);
        for (page, area) in [
            (Page::Processes, Area::Columns),
            (Page::Details, Area::DetailsColumns),
            (Page::Users, Area::UsersColumns),
        ] {
            if self.shows(Area::Tabs, page.tab()) {
                parts.extend(self.visible(area));
            }
        }
        let gpu_page =
            self.shows(Area::Tabs, Page::Performance.tab()) && self.performance.wants_gpu();
        let start = if gpu_page {
            DataNeeds::GPU
        } else {
            DataNeeds::NONE
        };
        parts
            .iter()
            .fold(start, |needs, part| needs.union(part.needs))
    }

    /// Why this cannot be shown as it is, by the rules of Customize mode.
    /// Without any device, there is nothing to say about devices.
    pub fn problem(&self, present: &[DeviceRef]) -> Option<LayoutError> {
        let names_rows = |area: Area| {
            self.visible(area)
                .iter()
                .any(|part| is_identity(area, part.id))
        };
        if self.visible(Area::Tabs).is_empty() {
            Some(LayoutError::LastTab)
        } else if !names_rows(Area::Columns) {
            Some(LayoutError::LastIdentityColumn)
        } else if !names_rows(Area::DetailsColumns) {
            Some(LayoutError::LastDetailsIdentityColumn)
        } else if !names_rows(Area::ServicesColumns) {
            Some(LayoutError::ServiceName)
        } else if !names_rows(Area::StartupColumns) {
            Some(LayoutError::StartupAppName)
        } else if !names_rows(Area::UsersColumns) {
            Some(LayoutError::UserName)
        } else if !present.is_empty() && self.performance.arrange(present).is_empty() {
            Some(LayoutError::LastDevice)
        } else {
            None
        }
    }

    /// IDs of the own commands it has a place for.
    pub fn commands(&self) -> BTreeSet<&str> {
        let parts = self.lists.values().flatten();
        parts.filter_map(|id| own_command_id(id)).collect()
    }

    /// Whether it says something about single devices, whose names say what
    /// a PC has.
    pub fn names_devices(&self) -> bool {
        self.performance.clone().forget_devices()
    }

    /// The same content for another PC, or from one. `command` gives the ID
    /// an own command has there, or `None` to leave it out. Without
    /// `devices`, nothing about single devices is left.
    pub fn for_others(&self, devices: bool, command: impl Fn(&str) -> Option<String>) -> Self {
        let mut content = self.clone();
        for (area, ids) in &mut content.lists {
            *ids = std::mem::take(ids)
                .into_iter()
                .filter_map(|id| match own_command_id(&id) {
                    Some(id) => command(id).map(|id| own_part_id(&id)),
                    // Unknown ones are of a newer version, which this is not.
                    None => part(*area, &id).is_some().then_some(id),
                })
                .collect();
        }
        for (area, widths) in &mut content.widths {
            widths.retain(|column, _| part(*area, column).is_some());
        }
        content.widths.retain(|_, widths| !widths.is_empty());
        if !devices {
            content.performance.forget_devices();
        }
        for setup in content.performance.own.values_mut() {
            for (area, ids) in &mut setup.lists {
                ids.retain(|id| part(*area, id).is_some());
            }
        }
        content.repaired()
    }

    /// A layout from another PC can hide every device this one has.
    pub fn with_a_device(mut self, present: &[DeviceRef]) -> Self {
        if !present.is_empty() && self.performance.arrange(present).is_empty() {
            self.performance.show_everything();
        }
        self
    }

    /// The same content without anything that could not be displayed safely.
    pub fn repaired(mut self) -> Self {
        self.normalize();
        self
    }

    /// Repair content that could not be displayed safely.
    fn normalize(&mut self) {
        // Areas this layout has never heard of start as they are in Full.
        let defaults = Self::built_in(BuiltIn::Full).lists;
        for (area, parts) in defaults {
            self.lists.entry(area).or_insert(parts);
        }
        for area in Area::ALL {
            let mut seen = HashSet::new();
            self.parts_mut(area).retain(|id| seen.insert(id.clone()));
        }
        for setup in self.performance.own.values_mut() {
            for parts in setup.lists.values_mut() {
                let mut seen = HashSet::new();
                parts.retain(|id| seen.insert(id.clone()));
            }
        }
        if self.visible(Area::Tabs).is_empty() {
            self.parts_mut(Area::Tabs)
                .insert(0, "processes".to_string());
        }
        for area in [
            Area::Columns,
            Area::DetailsColumns,
            Area::ServicesColumns,
            Area::StartupColumns,
            Area::UsersColumns,
        ] {
            if !self.parts(area).iter().any(|id| is_identity(area, id)) {
                self.parts_mut(area).insert(0, "name".to_string());
            }
        }
        self.repair_sort();
    }

    /// Sorting by a column nobody can see is confusing, so fall back to CPU,
    /// then to the first column.
    fn repair_sort(&mut self) {
        let fallback = |content: &Self, area: Area, sort: &SavedSort| {
            if content.shows(area, &sort.column) {
                return None;
            }
            let column = if content.shows(area, "cpu") {
                "cpu"
            } else {
                content
                    .visible(area)
                    .first()
                    .map_or("name", |column| column.id)
            };
            Some(SavedSort::natural(column))
        };
        if let Some(sort) = fallback(self, Area::Columns, &self.sort) {
            self.sort = sort;
        }
        if let Some(sort) = fallback(self, Area::DetailsColumns, &self.details_sort) {
            self.details_sort = sort;
        }
    }
}

/// Whether a column is enough to tell what a row is.
fn is_identity(area: Area, id: &str) -> bool {
    match area {
        Area::Columns => IDENTITY_COLUMNS.contains(&id),
        Area::DetailsColumns => DETAILS_IDENTITY_COLUMNS.contains(&id),
        Area::ServicesColumns | Area::StartupColumns | Area::UsersColumns => id == "name",
        _ => false,
    }
}

/// One named layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub id: String,
    pub name: String,
    pub built_in: Option<BuiltIn>,
    /// Parts were hidden, shown, or moved. Widths and sorting do not count.
    pub edited: bool,
    /// Catalog revision this layout has been brought up to.
    pub revision: u32,
    /// Catalog revision whose new parts the user has had a chance to see.
    pub seen: u32,
    pub content: LayoutContent,
    /// Content at creation, for layouts the user made.
    pub original: Option<LayoutContent>,
}

impl Layout {
    fn built_in(which: BuiltIn, id: String, name: String) -> Self {
        Self {
            id,
            name,
            built_in: Some(which),
            edited: false,
            revision: CATALOG_REVISION,
            seen: CATALOG_REVISION,
            content: LayoutContent::built_in(which),
            original: None,
        }
    }
}

/// A part someone hid, and whether that is for one device only.
#[derive(Debug, Clone, PartialEq)]
pub struct HiddenPart {
    pub part: &'static PartSpec,
    pub scope: Scope,
}

/// Why an edit was refused. `Display` gives the text shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    LastTab,
    LastIdentityColumn,
    LastDetailsIdentityColumn,
    ServiceName,
    StartupAppName,
    UserName,
    LastDevice,
    LastLayout,
    EmptyName,
    NameTooLong,
    NameTaken,
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::LastTab => "Keep at least one tab.",
            Self::LastIdentityColumn => {
                "Keep Name, Process name or PID, so rows can be told apart."
            }
            Self::LastDetailsIdentityColumn => "Keep Name or PID, so rows can be told apart.",
            Self::ServiceName => "Keep Name, so services can be told apart.",
            Self::StartupAppName => "Keep Name, so startup apps can be told apart.",
            Self::UserName => "Keep User, so users and processes can be told apart.",
            Self::LastDevice => "Keep at least one device.",
            Self::LastLayout => "Keep at least one layout.",
            Self::EmptyName => "Enter a name.",
            Self::NameTooLong => "Use 30 characters or fewer.",
            Self::NameTaken => "That name is already used.",
        })
    }
}

impl std::error::Error for LayoutError {}

/// Every layout in switcher order, plus the active one. Never empty.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutSet {
    layouts: Vec<Layout>,
    active: usize,
    /// IDs that belong to damaged files and must not be written to.
    reserved: Vec<String>,
}

impl LayoutSet {
    /// Full, Simple, and Gaming, with Full active.
    pub fn built_ins() -> Self {
        Self::built_ins_reserving(Vec::new())
    }

    pub fn built_ins_reserving(reserved: Vec<String>) -> Self {
        let mut set = Self {
            layouts: Vec::new(),
            active: 0,
            reserved,
        };
        set.restore_missing_built_ins();
        set
    }

    /// `None` when there are no layouts. An unknown `active` selects the first.
    pub fn from_parts(
        mut layouts: Vec<Layout>,
        active: &str,
        reserved: Vec<String>,
    ) -> Option<Self> {
        if layouts.is_empty() {
            return None;
        }
        for layout in &mut layouts {
            layout.content.normalize();
            if let Some(original) = &mut layout.original {
                original.normalize();
            }
        }
        let active = layouts
            .iter()
            .position(|layout| layout.id == active)
            .unwrap_or(0);
        let mut set = Self {
            layouts,
            active,
            reserved,
        };
        set.separate_names();
        Some(set)
    }

    /// Number names that appear twice, which only edited files can cause.
    fn separate_names(&mut self) {
        for index in 1..self.layouts.len() {
            let name = self.layouts[index].name.to_lowercase();
            let taken = self.layouts[..index]
                .iter()
                .any(|layout| layout.name.to_lowercase() == name);
            if taken {
                // Leave room for the number.
                let base: String = self.layouts[index]
                    .name
                    .chars()
                    .take(MAX_NAME_CHARS - 4)
                    .collect();
                self.layouts[index].name = self.free_name(base.trim_end());
            }
        }
    }

    pub fn layouts(&self) -> &[Layout] {
        &self.layouts
    }

    pub fn active(&self) -> &Layout {
        &self.layouts[self.active]
    }

    fn active_mut(&mut self) -> &mut Layout {
        &mut self.layouts[self.active]
    }

    pub fn reserved_ids(&self) -> &[String] {
        &self.reserved
    }

    pub fn switch(&mut self, id: &str) -> bool {
        match self.layouts.iter().position(|layout| layout.id == id) {
            Some(index) => {
                self.active = index;
                true
            }
            None => false,
        }
    }

    /// Copy the active layout, make the copy active, and return its ID.
    pub fn create_from_active(&mut self) -> String {
        let source = self.active();
        let content = source.content.clone();
        let (revision, seen) = (source.revision, source.seen);
        let id = self.free_id(|_| false);
        let name = self.free_name(NEW_LAYOUT_NAME);
        self.layouts.push(Layout {
            id: id.clone(),
            name,
            built_in: None,
            edited: false,
            revision,
            seen,
            original: Some(content.clone()),
            content,
        });
        self.active = self.layouts.len() - 1;
        id
    }

    pub fn rename_active(&mut self, name: &str) -> Result<(), LayoutError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(LayoutError::EmptyName);
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(LayoutError::NameTooLong);
        }
        let lowered = name.to_lowercase();
        let taken =
            self.layouts.iter().enumerate().any(|(index, layout)| {
                index != self.active && layout.name.to_lowercase() == lowered
            });
        if taken {
            return Err(LayoutError::NameTaken);
        }
        self.active_mut().name = name.to_string();
        Ok(())
    }

    /// The next layout becomes active, or the previous one at the end.
    pub fn delete_active(&mut self) -> Result<(), LayoutError> {
        if self.layouts.len() == 1 {
            return Err(LayoutError::LastLayout);
        }
        self.layouts.remove(self.active);
        self.active = self.active.min(self.layouts.len() - 1);
        Ok(())
    }

    pub fn move_layout(&mut self, id: &str, to_index: usize) {
        let Some(from) = self.layouts.iter().position(|layout| layout.id == id) else {
            return;
        };
        let active = self.active().id.clone();
        let layout = self.layouts.remove(from);
        let to = to_index.min(self.layouts.len());
        self.layouts.insert(to, layout);
        self.switch(&active);
    }

    pub fn hide(&mut self, area: Area, id: &str) -> Result<(), LayoutError> {
        self.hide_in(&Scope::Shared, area, id)
    }

    /// Like [`Self::hide`], for all devices or only one.
    pub fn hide_in(&mut self, scope: &Scope, area: Area, id: &str) -> Result<(), LayoutError> {
        let layout = self.active_mut();
        if !layout.content.shows_for(area, id, scope) {
            return Ok(());
        }
        let visible = layout.content.visible_for(area, scope);
        if area == Area::Tabs && visible.len() == 1 {
            return Err(LayoutError::LastTab);
        }
        if is_identity(area, id)
            && visible
                .iter()
                .filter(|part| is_identity(area, part.id))
                .count()
                == 1
        {
            return Err(match area {
                Area::DetailsColumns => LayoutError::LastDetailsIdentityColumn,
                Area::ServicesColumns => LayoutError::ServiceName,
                Area::StartupColumns => LayoutError::StartupAppName,
                Area::UsersColumns => LayoutError::UserName,
                _ => LayoutError::LastIdentityColumn,
            });
        }
        layout
            .content
            .list_mut(area, scope)
            .retain(|shown| shown != id);
        layout.content.repair_sort();
        layout.edited = true;
        Ok(())
    }

    /// Add a part to the end of its area.
    pub fn show(&mut self, area: Area, id: &str) {
        self.show_in(&Scope::Shared, area, id);
    }

    /// Like [`Self::show`], for all devices or only one.
    pub fn show_in(&mut self, scope: &Scope, area: Area, id: &str) {
        let layout = self.active_mut();
        if part(area, id).is_none() || layout.content.shows_for(area, id, scope) {
            return;
        }
        layout.content.list_mut(area, scope).push(id.to_string());
        layout.edited = true;
    }

    /// Move a part to a position counted among the visible parts. Unknown
    /// parts keep their place after the part before them.
    pub fn move_part(&mut self, area: Area, id: &str, to_visible_index: usize) {
        self.move_part_in(&Scope::Shared, area, id, to_visible_index);
    }

    /// Like [`Self::move_part`], for all devices or only one.
    pub fn move_part_in(&mut self, scope: &Scope, area: Area, id: &str, to_visible_index: usize) {
        let layout = self.active_mut();
        // The extras around the tabs each have a fixed place.
        if area == Area::Bar || !layout.content.shows_for(area, id, scope) {
            return;
        }
        let before = layout.content.parts_for(area, scope).to_vec();
        let mut ids = before.clone();
        ids.retain(|shown| shown != id);
        let known: Vec<usize> = ids
            .iter()
            .enumerate()
            .filter(|(_, id)| part(area, id).is_some())
            .map(|(index, _)| index)
            .collect();
        let index = match known.get(to_visible_index) {
            Some(index) => *index,
            None => ids.len(),
        };
        ids.insert(index, id.to_string());
        if ids != before {
            *layout.content.list_mut(area, scope) = ids;
            layout.edited = true;
        }
    }

    /// Bring a hidden part back to where it can be seen: its page's tab and,
    /// for a small graph or a number, the section around it come back too.
    pub fn add_back(&mut self, hidden: &HiddenPart) {
        let HiddenPart { part, scope } = hidden;
        self.show_in(scope, part.area, part.id);
        let section = match part.area {
            Area::Graphs(kind) => Some((kind, "extra_graphs")),
            Area::Numbers(kind) => Some((kind, "numbers")),
            _ => None,
        };
        if let Some((kind, id)) = section {
            self.show_in(scope, Area::Sections(kind), id);
        }
        if let Some(page) = part.area.page() {
            self.show(Area::Tabs, page.tab());
        }
    }

    pub fn hide_device(&mut self, id: &str, present: &[DeviceRef]) -> Result<(), LayoutError> {
        self.edit_devices(|setup| setup.hide(id, present))
    }

    /// Hide every device of a kind, including ones added later.
    pub fn hide_kind(
        &mut self,
        kind: DeviceKind,
        present: &[DeviceRef],
    ) -> Result<(), LayoutError> {
        self.edit_devices(|setup| setup.hide_kind(kind, present))
    }

    fn edit_devices(
        &mut self,
        change: impl FnOnce(&mut PerformanceSetup) -> bool,
    ) -> Result<(), LayoutError> {
        let layout = self.active_mut();
        let before = layout.content.performance.clone();
        if !change(&mut layout.content.performance) {
            return Err(LayoutError::LastDevice);
        }
        layout.edited |= layout.content.performance != before;
        Ok(())
    }

    pub fn show_device(&mut self, device: &DeviceRef) {
        let layout = self.active_mut();
        layout.content.performance.show(device);
        layout.edited = true;
    }

    pub fn show_kind(&mut self, kind: DeviceKind) {
        let layout = self.active_mut();
        layout.content.performance.show_kind(kind);
        layout.edited = true;
    }

    pub fn move_device(&mut self, id: &str, to: usize, present: &[DeviceRef]) {
        let layout = self.active_mut();
        layout.content.performance.move_to(id, to, present);
    }

    pub fn set_graph_size(&mut self, scope: &Scope, kind: DeviceKind, size: GraphSize) {
        let content = &mut self.active_mut().content;
        match scope {
            Scope::Shared => {
                content.performance.graph_size.insert(kind, size);
            }
            Scope::Device(id) => content.separate(id, kind).graph_size = size,
        }
    }

    /// Let a device follow the others of its kind again.
    pub fn use_shared_setup(&mut self, id: &str) {
        self.active_mut().content.performance.own.remove(id);
    }

    /// Change where the device list is and what the page shows at once.
    pub fn set_performance(&mut self, change: impl FnOnce(&mut PerformanceSetup)) {
        change(&mut self.active_mut().content.performance);
    }

    pub fn set_width(&mut self, area: Area, column: &str, width: f32) {
        self.active_mut()
            .content
            .widths
            .entry(area)
            .or_default()
            .insert(column.to_string(), width);
    }

    pub fn set_name_auto_grow(&mut self, on: bool) {
        self.active_mut().content.name_auto_grow = on;
    }

    pub fn set_sort(&mut self, sort: SavedSort) {
        self.active_mut().content.sort = sort;
    }

    pub fn set_group_by(&mut self, by: GroupBy) {
        self.active_mut().content.group_by = by;
    }

    pub fn set_details_sort(&mut self, sort: SavedSort) {
        self.active_mut().content.details_sort = sort;
    }

    pub fn set_tab_bar(&mut self, tab_bar: TabBar) {
        self.active_mut().content.tab_bar = tab_bar;
    }

    /// Change settings that used to be shared by every layout.
    pub fn adopt_shared(&mut self, change: impl Fn(&mut LayoutContent)) {
        for layout in &mut self.layouts {
            change(&mut layout.content);
            layout.content.repair_sort();
            if let Some(original) = &mut layout.original {
                change(original);
                original.repair_sort();
            }
        }
    }

    /// Return the active layout to its original form. Its name is kept.
    pub fn reset_active(&mut self) {
        let layout = self.active_mut();
        match layout.built_in {
            Some(which) => {
                layout.content = LayoutContent::built_in(which);
                layout.revision = CATALOG_REVISION;
            }
            None => {
                if let Some(original) = &layout.original {
                    layout.content = original.clone();
                }
            }
        }
        layout.edited = false;
    }

    /// Bring back deleted built-in layouts and change nothing else.
    pub fn restore_missing_built_ins(&mut self) {
        for which in BuiltIn::ALL {
            if self
                .layouts
                .iter()
                .any(|layout| layout.built_in == Some(which))
            {
                continue;
            }
            let id = std::iter::once(which.id().to_string())
                .chain((2..).map(|number| format!("{}-{number}", which.id())))
                .find(|id| self.id_is_free(id))
                .expect("an unused number always exists");
            let name = self.free_name(which.name());
            self.layouts.push(Layout::built_in(which, id, name));
        }
    }

    /// Bring a layout back as it was, also when it was deleted since.
    pub fn restore(&mut self, mut layout: Layout) {
        let index = self.layouts.iter().position(|known| known.id == layout.id);
        if let Some(index) = index {
            // Its own current name does not count as taken.
            self.layouts[index].name.clear();
        }
        let mut name = self.free_name(&layout.name);
        if name.chars().count() > MAX_NAME_CHARS {
            // Leave room for the number.
            let base: String = layout.name.chars().take(MAX_NAME_CHARS - 4).collect();
            name = self.free_name(base.trim_end());
        }
        layout.name = name;
        match index {
            Some(index) => self.layouts[index] = layout,
            None => self.layouts.push(layout),
        }
    }

    /// Return every built-in layout to its original form. Layouts the user
    /// made are kept.
    pub fn reset_built_ins(&mut self) {
        for index in 0..self.layouts.len() {
            let Some(which) = self.layouts[index].built_in else {
                continue;
            };
            let id = self.layouts[index].id.clone();
            // Free the current name first, so "Full" can become "Full" again.
            self.layouts[index].name.clear();
            let name = self.free_name(which.name());
            self.layouts[index] = Layout::built_in(which, id, name);
        }
        self.restore_missing_built_ins();
    }

    /// Hidden parts that arrived since the user last customized this layout.
    pub fn new_parts(&self) -> Vec<&'static PartSpec> {
        self.new_parts_from(catalog())
    }

    fn new_parts_from<'a>(&self, catalog: &'a [PartSpec]) -> Vec<&'a PartSpec> {
        let layout = self.active();
        catalog
            .iter()
            .filter(|part| part.since > layout.seen && !layout.content.shows(part.area, part.id))
            .collect()
    }

    pub fn mark_parts_seen(&mut self) {
        let layout = self.active_mut();
        layout.revision = CATALOG_REVISION;
        layout.seen = CATALOG_REVISION;
    }

    /// Give built-in layouts the user never edited their current definition.
    /// Widths and sorting are kept.
    pub fn apply_update(&mut self, catalog: &[PartSpec], revision: u32) {
        for layout in &mut self.layouts {
            let Some(which) = layout.built_in else {
                continue;
            };
            if layout.edited || layout.revision >= revision {
                continue;
            }
            let current = LayoutContent::built_in_from(catalog, which);
            layout.content = LayoutContent {
                widths: std::mem::take(&mut layout.content.widths),
                name_auto_grow: layout.content.name_auto_grow,
                sort: layout.content.sort.clone(),
                group_by: layout.content.group_by,
                details_sort: layout.content.details_sort.clone(),
                tab_bar: layout.content.tab_bar,
                performance: std::mem::take(&mut layout.content.performance),
                ..current
            };
            layout.content.repair_sort();
            layout.revision = revision;
        }
    }

    /// An ID for a new layout that is not `taken` either.
    pub fn free_id(&self, taken: impl Fn(&str) -> bool) -> String {
        (1..)
            .map(|number| format!("layout-{number}"))
            .find(|id| self.id_is_free(id) && !taken(id))
            .expect("an unused number always exists")
    }

    fn id_is_free(&self, id: &str) -> bool {
        !self.reserved.iter().any(|reserved| reserved == id)
            && !self.layouts.iter().any(|layout| layout.id == id)
    }

    /// The name, or the same with a number when another layout has it.
    pub fn free_name(&self, base: &str) -> String {
        std::iter::once(base.to_string())
            .chain((2..).map(|number| format!("{base} {number}")))
            .find(|name| {
                let lowered = name.to_lowercase();
                !self
                    .layouts
                    .iter()
                    .any(|layout| layout.name.to_lowercase() == lowered)
            })
            .expect("an unused number always exists")
    }
}

/// Undo steps for one Customize session, across every layout.
#[derive(Debug, Clone, Default)]
pub struct EditHistory {
    steps: Vec<LayoutSet>,
}

impl EditHistory {
    /// Remember the layouts as they were before an edit.
    pub fn record(&mut self, before: &LayoutSet) {
        self.steps.push(before.clone());
    }

    /// Returns false when there is nothing left to undo.
    pub fn undo(&mut self, set: &mut LayoutSet) -> bool {
        match self.steps.pop() {
            Some(before) => {
                *set = before;
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.steps.is_empty()
    }

    pub fn clear(&mut self) {
        self.steps.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::{BuiltIn, DataNeeds, PartSpec, catalog};

    fn ids(which: BuiltIn, area: Area) -> Vec<String> {
        LayoutContent::built_in(which).parts(area).to_vec()
    }

    fn strings(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    /// A catalog revision from the future.
    const NEXT: u32 = CATALOG_REVISION + 1;

    fn set_list(content: &mut LayoutContent, area: Area, ids: &[&str]) {
        content.lists.insert(area, strings(ids));
    }

    fn sort(column: &str, descending: bool) -> SavedSort {
        SavedSort {
            column: column.to_string(),
            descending,
        }
    }

    fn by_id<'a>(set: &'a LayoutSet, id: &str) -> &'a Layout {
        set.layouts().iter().find(|l| l.id == id).unwrap()
    }

    #[test]
    fn built_ins_match_the_design() {
        assert_eq!(
            ids(BuiltIn::Full, Area::Columns),
            [
                "name",
                "status",
                "publisher",
                "pid",
                "cpu",
                "ram",
                "disk",
                "network",
                "gpu"
            ]
        );
        assert_eq!(ids(BuiltIn::Simple, Area::Columns), ["name", "cpu", "ram"]);
        assert_eq!(
            ids(BuiltIn::Gaming, Area::Columns),
            ["name", "cpu", "gpu", "ram"]
        );
        assert_eq!(
            ids(BuiltIn::Gaming, Area::Toolbar),
            ["search", "end", "efficiency"]
        );
        assert_eq!(ids(BuiltIn::Simple, Area::Toolbar), ["search", "end"]);
        assert_eq!(
            ids(BuiltIn::Simple, Area::Tabs),
            ["processes", "performance"]
        );
        assert_eq!(ids(BuiltIn::Simple, Area::Menu).len(), 11);
    }

    #[test]
    fn last_tab_and_last_identity_column_stay() {
        let mut set = LayoutSet::built_ins();
        set.switch("simple");
        assert_eq!(
            set.hide(Area::Columns, "name"),
            Err(LayoutError::LastIdentityColumn)
        );
        set.show(Area::Columns, "pid");
        assert_eq!(set.hide(Area::Columns, "name"), Ok(()));
        set.hide(Area::Tabs, "performance").unwrap();
        assert_eq!(set.hide(Area::Tabs, "processes"), Err(LayoutError::LastTab));
    }

    #[test]
    fn details_and_services_rows_can_always_be_told_apart() {
        let mut set = LayoutSet::built_ins();
        set.hide(Area::DetailsColumns, "name").unwrap();
        assert_eq!(
            set.hide(Area::DetailsColumns, "pid"),
            Err(LayoutError::LastDetailsIdentityColumn)
        );
        set.hide(Area::ServicesColumns, "pid").unwrap();
        assert_eq!(
            set.hide(Area::ServicesColumns, "name"),
            Err(LayoutError::ServiceName)
        );
        // "name" is only special where it is a column.
        assert_eq!(set.hide(Area::Bar, "logo"), Ok(()));
    }

    #[test]
    fn every_part_can_be_hidden_and_added_back() {
        for which in BuiltIn::ALL {
            for part in catalog() {
                let mut set = LayoutSet::built_ins();
                set.switch(which.id());
                set.show(part.area, part.id);
                set.set_width(part.area, part.id, 123.0);
                if let Err(error) = set.hide(part.area, part.id) {
                    assert!(
                        matches!(
                            error,
                            LayoutError::LastIdentityColumn
                                | LayoutError::ServiceName
                                | LayoutError::StartupAppName
                                | LayoutError::UserName
                        ),
                        "{:?} {}: {error}",
                        part.area,
                        part.id
                    );
                    continue;
                }
                assert!(!set.active().content.shows(part.area, part.id));
                set.show(part.area, part.id);
                assert!(set.active().content.shows(part.area, part.id));
                assert_eq!(set.active().content.width(part.area, part.id), Some(123.0));
            }
        }
    }

    #[test]
    fn new_areas_start_full_and_emptied_areas_stay_empty() {
        let mut layout = LayoutSet::built_ins().active().clone();
        layout.edited = true;
        layout.content.lists.remove(&Area::DetailsColumns);
        set_list(&mut layout.content, Area::DetailsMenu, &[]);
        let set = LayoutSet::from_parts(vec![layout], "full", Vec::new()).unwrap();
        let content = &set.active().content;
        assert_eq!(content.visible(Area::DetailsColumns).len(), 18);
        assert!(content.visible(Area::DetailsMenu).is_empty());
    }

    #[test]
    fn every_built_in_starts_with_the_whole_of_the_newer_pages() {
        for which in BuiltIn::ALL {
            let content = LayoutContent::built_in(which);
            for part in catalog().iter().filter(|part| part.since == 2) {
                assert!(content.shows(part.area, part.id), "{which:?} {}", part.id);
            }
        }
    }

    #[test]
    fn hiding_the_sorted_details_column_falls_back() {
        let mut set = LayoutSet::built_ins();
        set.set_details_sort(sort("path", true));
        set.hide(Area::DetailsColumns, "path").unwrap();
        assert_eq!(set.active().content.details_sort, sort("cpu", true));
        set.hide(Area::DetailsColumns, "cpu").unwrap();
        assert_eq!(set.active().content.details_sort, sort("name", false));
        // The two tables are sorted separately.
        assert_eq!(set.active().content.sort, sort("cpu", true));
    }

    #[test]
    fn details_data_is_only_needed_by_shown_details_columns() {
        let mut content = LayoutContent::built_in(BuiltIn::Full);
        set_list(&mut content, Area::Tabs, &["details"]);
        set_list(&mut content, Area::DetailsColumns, &["name", "cpu"]);
        assert_eq!(content.needs(), DataNeeds::NONE);
        set_list(&mut content, Area::DetailsColumns, &["name", "threads"]);
        assert_eq!(content.needs(), DataNeeds::DETAILS);
    }

    #[test]
    fn hiding_the_sorted_column_falls_back() {
        let mut set = LayoutSet::built_ins();
        set.switch("simple");
        set.set_sort(sort("ram", false));
        set.hide(Area::Columns, "ram").unwrap();
        assert_eq!(set.active().content.sort, sort("cpu", true));
        set.hide(Area::Columns, "cpu").unwrap();
        assert_eq!(set.active().content.sort, sort("name", false));
    }

    #[test]
    fn undo_covers_delete_across_layouts() {
        let mut set = LayoutSet::built_ins();
        let mut history = EditHistory::default();
        history.record(&set);
        set.hide(Area::Columns, "gpu").unwrap();
        history.record(&set);
        set.delete_active().unwrap();
        assert_eq!(set.active().id, "simple");
        assert!(history.undo(&mut set));
        assert_eq!(set.active().id, "full");
        assert!(!set.active().content.shows(Area::Columns, "gpu"));
        assert!(history.undo(&mut set));
        assert!(set.active().content.shows(Area::Columns, "gpu"));
        assert!(!history.undo(&mut set));
    }

    #[test]
    fn deleting_the_last_in_order_selects_the_previous() {
        let mut set = LayoutSet::built_ins();
        set.switch("gaming");
        set.delete_active().unwrap();
        assert_eq!(set.active().id, "simple");
    }

    #[test]
    fn the_only_layout_cannot_be_deleted() {
        let mut set = LayoutSet::built_ins();
        set.delete_active().unwrap();
        set.delete_active().unwrap();
        assert_eq!(set.delete_active(), Err(LayoutError::LastLayout));
        assert_eq!(set.layouts().len(), 1);
    }

    #[test]
    fn names_are_trimmed_unique_and_limited() {
        let mut set = LayoutSet::built_ins();
        assert_eq!(set.rename_active("  "), Err(LayoutError::EmptyName));
        assert_eq!(set.rename_active("SIMPLE"), Err(LayoutError::NameTaken));
        assert_eq!(
            set.rename_active(&"x".repeat(31)),
            Err(LayoutError::NameTooLong)
        );
        assert_eq!(set.rename_active(&"é".repeat(30)), Ok(()));
        assert_eq!(set.rename_active("  Work  "), Ok(()));
        assert_eq!(set.active().name, "Work");
        assert_eq!(set.rename_active("WORK"), Ok(()));
        assert_eq!(set.active().name, "WORK");
    }

    #[test]
    fn user_layout_resets_to_how_it_was_created() {
        let mut set = LayoutSet::built_ins();
        set.switch("simple");
        let id = set.create_from_active();
        assert_eq!(id, "layout-1");
        assert_eq!(set.active().name, "My layout");
        set.rename_active("Mine").unwrap();
        set.hide(Area::Columns, "ram").unwrap();
        set.reset_active();
        assert_eq!(
            set.active().content.parts(Area::Columns),
            ["name", "cpu", "ram"]
        );
        assert_eq!(set.active().name, "Mine");
    }

    #[test]
    fn restoring_a_built_in_never_takes_a_users_name() {
        let mut set = LayoutSet::built_ins();
        set.switch("simple");
        set.delete_active().unwrap();
        let user = set.create_from_active();
        set.rename_active("Simple").unwrap();
        set.restore_missing_built_ins();
        assert_eq!(by_id(&set, "simple").name, "Simple 2");
        assert_eq!(by_id(&set, &user).name, "Simple");
    }

    #[test]
    fn restore_missing_leaves_edited_built_ins_alone() {
        let mut set = LayoutSet::built_ins();
        set.hide(Area::Columns, "gpu").unwrap();
        set.restore_missing_built_ins();
        assert_eq!(set.layouts().len(), 3);
        assert!(!set.active().content.shows(Area::Columns, "gpu"));
    }

    #[test]
    fn resetting_built_ins_overwrites_edits_and_keeps_user_layouts() {
        let mut set = LayoutSet::built_ins();
        set.hide(Area::Columns, "gpu").unwrap();
        let user = set.create_from_active();
        set.switch("simple");
        set.delete_active().unwrap();
        set.reset_built_ins();
        assert!(by_id(&set, "full").content.shows(Area::Columns, "gpu"));
        assert!(!by_id(&set, "full").edited);
        assert!(!by_id(&set, &user).content.shows(Area::Columns, "gpu"));
        assert_eq!(set.layouts().len(), 4);
    }

    #[test]
    fn unknown_parts_are_ignored_but_kept_when_moving() {
        let mut layout = LayoutSet::built_ins().active().clone();
        set_list(
            &mut layout.content,
            Area::Columns,
            &["name", "future", "cpu", "ram"],
        );
        let mut set = LayoutSet::from_parts(vec![layout], "full", Vec::new()).unwrap();
        set.move_part(Area::Columns, "ram", 0);
        assert_eq!(
            set.active().content.parts(Area::Columns),
            ["ram", "name", "future", "cpu"]
        );
        assert_eq!(set.active().content.visible(Area::Columns).len(), 3);
        set.move_part(Area::Columns, "ram", 2);
        assert_eq!(
            set.active().content.parts(Area::Columns),
            ["name", "future", "cpu", "ram"]
        );
    }

    #[test]
    fn unusable_saved_content_is_repaired() {
        let mut layout = LayoutSet::built_ins().active().clone();
        set_list(&mut layout.content, Area::Tabs, &["future"]);
        set_list(
            &mut layout.content,
            Area::Columns,
            &["cpu", "cpu", "future"],
        );
        layout.content.sort = sort("gone", true);
        let set = LayoutSet::from_parts(vec![layout], "missing", Vec::new()).unwrap();
        let content = &set.active().content;
        assert!(content.shows(Area::Tabs, "processes"));
        assert_eq!(content.parts(Area::Columns), ["name", "cpu", "future"]);
        assert_eq!(content.sort, sort("cpu", true));
        assert!(LayoutSet::from_parts(Vec::new(), "full", Vec::new()).is_none());
    }

    #[test]
    fn updates_reach_only_unedited_built_ins_a_part_belongs_to() {
        let mut updated = catalog().to_vec();
        updated.push(PartSpec {
            id: "temp",
            area: Area::Columns,
            label: "Temperature",
            about: "How hot it is.",
            needs: DataNeeds::NONE,
            built_ins: &[BuiltIn::Full, BuiltIn::Gaming],
            since: NEXT,
        });
        let mut set = LayoutSet::built_ins();
        set.set_width(Area::Columns, "cpu", 99.0);
        set.set_sort(sort("name", false));
        set.set_group_by(GroupBy::Publisher);
        let user = set.create_from_active();
        set.switch("gaming");
        set.hide(Area::Columns, "gpu").unwrap();

        set.apply_update(&updated, NEXT);

        let has_temp = |id: &str| {
            by_id(&set, id)
                .content
                .parts(Area::Columns)
                .contains(&"temp".to_string())
        };
        assert!(has_temp("full"));
        assert!(!has_temp("simple"));
        assert!(!has_temp("gaming"));
        assert!(!has_temp(&user));
        let full = by_id(&set, "full");
        assert_eq!(full.content.width(Area::Columns, "cpu"), Some(99.0));
        assert_eq!(full.content.sort, sort("name", false));
        assert_eq!(full.content.group_by, GroupBy::Publisher);
        assert_eq!(full.revision, NEXT);
        assert_eq!(by_id(&set, "gaming").revision, CATALOG_REVISION);
    }

    #[test]
    fn hidden_parts_from_a_newer_catalog_are_new_until_seen() {
        let mut layout = LayoutSet::built_ins().active().clone();
        layout.revision = 0;
        layout.seen = 0;
        layout.edited = true;
        let mut set = LayoutSet::from_parts(vec![layout], "full", Vec::new()).unwrap();
        let new: Vec<&str> = set.new_parts().iter().map(|part| part.id).collect();
        assert_eq!(
            new,
            [
                "gpu_engine",
                "power",
                "power_usage",
                "power_usage_trend",
                "isolation",
                "process_name",
                "command_line",
                "ram_full",
                "ram_both",
            ]
        );
        set.mark_parts_seen();
        assert!(set.new_parts().is_empty());
    }

    #[test]
    fn width_and_sort_changes_do_not_count_as_editing() {
        let mut set = LayoutSet::built_ins();
        set.set_width(Area::Columns, "cpu", 90.0);
        set.set_name_auto_grow(false);
        set.set_sort(sort("name", false));
        set.set_group_by(GroupBy::Nothing);
        assert!(!set.active().edited);
        set.hide(Area::Columns, "gpu").unwrap();
        assert!(set.active().edited);
        set.reset_active();
        assert!(!set.active().edited);
        assert!(set.active().content.widths.is_empty());
        assert_eq!(set.active().content.group_by, GroupBy::Type);
    }

    #[test]
    fn extras_around_the_tabs_are_hidden_but_not_moved() {
        let mut set = LayoutSet::built_ins();
        let before = set.clone();
        set.move_part(Area::Bar, "hints", 0);
        assert_eq!(set, before);
        set.hide(Area::Bar, "hints").unwrap();
        assert_eq!(set.active().content.parts(Area::Bar), ["logo", "label"]);
    }

    fn only(id: &str) -> Scope {
        Scope::Device(id.to_string())
    }

    #[test]
    fn only_this_disk_copies_the_shared_setup_once() {
        let area = Area::Numbers(DeviceKind::Disk);
        let (a, b) = (only("disk:A"), only("disk:B"));
        let mut set = LayoutSet::built_ins();
        set.hide(area, "type").unwrap();
        set.hide_in(&a, area, "model").unwrap();
        let content = &set.active().content;
        // A keeps what was hidden for all, and hides one more.
        assert!(!content.shows_for(area, "type", &a));
        assert!(!content.shows_for(area, "model", &a));
        assert!(content.shows_for(area, "model", &b));
        assert!(content.shows(area, "model"));

        // From now on the shared setup passes A by.
        set.hide(area, "capacity").unwrap();
        set.set_graph_size(&Scope::Shared, DeviceKind::Disk, GraphSize::Large);
        let content = &set.active().content;
        assert!(content.shows_for(area, "capacity", &a));
        assert!(!content.shows_for(area, "capacity", &b));
        assert_eq!(content.graph_size(DeviceKind::Disk, &a), GraphSize::Medium);
        assert_eq!(content.graph_size(DeviceKind::Disk, &b), GraphSize::Large);

        set.use_shared_setup("disk:A");
        let content = &set.active().content;
        assert!(!content.shows_for(area, "capacity", &a));
        assert!(content.shows_for(area, "model", &a));
    }

    #[test]
    fn moving_and_adding_work_for_one_device() {
        let area = Area::Sections(DeviceKind::Gpu);
        let gpu = only("gpu:G");
        let mut set = LayoutSet::built_ins();
        set.move_part_in(&gpu, area, "numbers", 0);
        set.hide_in(&gpu, area, "heading").unwrap();
        set.show_in(&gpu, area, "heading");
        assert_eq!(
            set.active().content.parts_for(area, &gpu),
            ["numbers", "main_graph", "extra_graphs", "heading"]
        );
        assert_eq!(set.active().content.parts(area)[0], "heading");
    }

    #[test]
    fn device_changes_can_be_undone_and_reset() {
        let present = [
            DeviceRef {
                id: "cpu".to_string(),
                kind: DeviceKind::Cpu,
                extra: false,
            },
            DeviceRef {
                id: "disk:A".to_string(),
                kind: DeviceKind::Disk,
                extra: false,
            },
        ];
        let mut set = LayoutSet::built_ins();
        let mut history = EditHistory::default();
        history.record(&set);
        set.hide_in(&only("disk:A"), Area::Numbers(DeviceKind::Disk), "read")
            .unwrap();
        history.record(&set);
        set.hide_device("disk:A", &present).unwrap();
        assert_eq!(
            set.hide_device("cpu", &present),
            Err(LayoutError::LastDevice)
        );
        assert!(set.active().edited);
        history.undo(&mut set);
        assert_eq!(set.active().content.performance.arrange(&present).len(), 2);
        assert_eq!(set.active().content.performance.own.len(), 1);
        history.undo(&mut set);
        assert!(set.active().content.performance.own.is_empty());
        set.hide_kind(DeviceKind::Disk, &present).unwrap();
        set.reset_active();
        assert_eq!(set.active().content, LayoutContent::built_in(BuiltIn::Full));
    }

    #[test]
    fn hiding_every_gpu_stops_its_counters() {
        let mut set = LayoutSet::built_ins();
        set.hide(Area::Columns, "gpu").unwrap();
        assert!(set.active().content.needs().contains(DataNeeds::GPU));
        set.hide_kind(DeviceKind::Gpu, &[]).unwrap();
        assert!(set.active().content.needs().contains(DataNeeds::GPU));
        set.hide(Area::UsersColumns, "gpu").unwrap();
        assert!(!set.active().content.needs().contains(DataNeeds::GPU));
    }

    #[test]
    fn the_tab_bar_belongs_to_the_layout() {
        let bottom = TabBar {
            side: Side::Bottom,
            style: TabStyle::Icons,
        };
        let mut set = LayoutSet::built_ins();
        set.set_tab_bar(bottom);
        assert_eq!(by_id(&set, "simple").content.tab_bar, TabBar::default());
        // An update must not move the tabs back.
        set.apply_update(catalog(), NEXT);
        assert_eq!(set.active().content.tab_bar, bottom);
        set.reset_active();
        assert_eq!(set.active().content.tab_bar, TabBar::default());
        for side in Side::ALL {
            assert_eq!(Side::from_id(side.id()), Some(side));
        }
        for style in TabStyle::ALL {
            assert_eq!(TabStyle::from_id(style.id()), Some(style));
        }
    }

    #[test]
    fn parts_new_to_a_built_in_are_labelled() {
        let mut updated = catalog().to_vec();
        updated.push(PartSpec {
            since: NEXT,
            built_ins: &[BuiltIn::Full],
            ..*part(Area::Columns, "gpu").unwrap()
        });
        let mut set = LayoutSet::built_ins();
        set.switch("simple");
        set.apply_update(&updated, NEXT);
        // Brought up to date, but nobody has looked at it yet.
        assert_eq!(set.active().revision, NEXT);
        assert_eq!(set.active().seen, CATALOG_REVISION);
        let labelled = |set: &LayoutSet| {
            set.new_parts_from(&updated)
                .iter()
                .any(|part| part.since == NEXT)
        };
        assert!(labelled(&set));
        set.mark_parts_seen();
        set.active_mut().seen = NEXT;
        assert!(!labelled(&set));
    }

    #[test]
    fn repaired_files_never_share_a_name() {
        let set = LayoutSet::built_ins();
        let mut layouts = set.layouts().to_vec();
        layouts[1].name = "FULL".to_string();
        layouts[2].name = "x".repeat(MAX_NAME_CHARS);
        let mut twin = layouts[2].clone();
        twin.id = "layout-1".to_string();
        layouts.push(twin);
        let set = LayoutSet::from_parts(layouts, "simple", Vec::new()).unwrap();
        let names: Vec<String> = set
            .layouts()
            .iter()
            .map(|layout| layout.name.to_lowercase())
            .collect();
        let unique: HashSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), 4, "{names:?}");
        assert_eq!(set.layouts()[0].name, "Full");
        assert_eq!(set.active().name, "FULL 2");
        assert!(
            names
                .iter()
                .all(|name| name.chars().count() <= MAX_NAME_CHARS)
        );
    }

    #[test]
    fn an_own_part_can_be_hidden_moved_and_added_back() {
        use crate::parts::{own_part_id, set_own_part};
        set_own_part("one", "Zip it");
        let id = own_part_id("one");
        for area in COMMAND_AREAS {
            let mut set = LayoutSet::built_ins();
            assert!(!set.active().content.shows(area, &id), "{area:?}");
            let listed = |set: &LayoutSet| {
                let hidden = set.active().content.hidden_parts();
                hidden.into_iter().find(|hidden| hidden.part.id == id)
            };
            assert_eq!(listed(&set).unwrap().part.area, Area::Menu);
            set.show(area, &id);
            set.move_part(area, &id, 0);
            assert_eq!(set.active().content.visible(area)[0].label, "Zip it");
            assert!(set.active().edited);
            assert_eq!(listed(&set), None, "shown somewhere");
            set.hide(area, &id).unwrap();
            set.add_back(&listed(&set).unwrap());
            assert!(set.active().content.shows(Area::Menu, &id));
        }
        // Nowhere else.
        assert!(part(Area::Columns, &id).is_none());
        // A new name reaches every layout at once.
        set_own_part("one", "Pack it");
        assert_eq!(part(Area::Menu, &id).unwrap().label, "Pack it");
    }

    #[test]
    fn reset_hides_commands_but_keeps_them() {
        use crate::parts::{own_part_id, own_parts, set_own_part};
        set_own_part("one", "Zip it");
        let id = own_part_id("one");
        let mut set = LayoutSet::built_ins();
        set.show(Area::Toolbar, &id);
        set.reset_active();
        assert!(!set.active().content.shows(Area::Toolbar, &id));
        assert_eq!(own_parts(Area::Toolbar).len(), 1);
    }

    #[test]
    fn adding_back_a_part_brings_its_page_back() {
        let number = Area::Numbers(DeviceKind::Disk);
        let mut set = LayoutSet::built_ins();
        set.hide(number, "model").unwrap();
        set.hide(Area::Sections(DeviceKind::Disk), "numbers")
            .unwrap();
        set.hide(Area::Tabs, "performance").unwrap();
        let hidden = set.active().content.hidden_parts();
        let model = hidden
            .iter()
            .find(|hidden| hidden.part.area == number)
            .unwrap();
        set.add_back(model);
        let content = &set.active().content;
        assert!(content.shows(number, "model"));
        assert!(content.shows(Area::Sections(DeviceKind::Disk), "numbers"));
        assert!(content.shows(Area::Tabs, "performance"));
    }

    #[test]
    fn every_hidden_part_is_listed_and_comes_back_in_every_layout() {
        for which in BuiltIn::ALL {
            let mut set = LayoutSet::built_ins();
            set.switch(which.id());
            for part in catalog() {
                // The few that must stay are refused.
                let _ = set.hide(part.area, part.id);
            }
            set.hide_in(&only("disk:A"), Area::Graphs(DeviceKind::Disk), "read")
                .unwrap();
            for hidden in set.active().content.hidden_parts() {
                set.add_back(&hidden);
                assert!(
                    set.active()
                        .content
                        .shows_for(hidden.part.area, hidden.part.id, &hidden.scope),
                    "{hidden:?}"
                );
            }
            assert!(set.active().content.hidden_parts().is_empty(), "{which:?}");
        }
    }

    #[test]
    fn what_one_device_hides_is_listed_for_that_device() {
        let mut set = LayoutSet::built_ins();
        let before = set.active().content.hidden_parts().len();
        let scope = only("disk:A");
        set.hide_in(&scope, Area::Numbers(DeviceKind::Disk), "model")
            .unwrap();
        let hidden = set.active().content.hidden_parts();
        assert_eq!(hidden.len(), before + 1);
        assert_eq!(hidden.last().unwrap().scope, scope);
        assert_eq!(hidden.last().unwrap().part.id, "model");
    }

    #[test]
    fn needs_follow_what_is_shown() {
        let mut full = LayoutContent::built_in(BuiltIn::Full);
        assert_eq!(
            full.needs(),
            DataNeeds::ALL
                .without(DataNeeds::POWER)
                .without(DataNeeds::ISOLATION)
        );
        full.lists
            .get_mut(&Area::Columns)
            .unwrap()
            .extend(["power".to_string(), "isolation".to_string()]);
        assert_eq!(full.needs(), DataNeeds::ALL);

        let mut simple = LayoutContent::built_in(BuiltIn::Simple);
        set_list(&mut simple, Area::Tabs, &["processes"]);
        assert_eq!(simple.needs(), DataNeeds::PRIVATE_RAM);
        simple
            .lists
            .get_mut(&Area::Columns)
            .unwrap()
            .push("power_usage".to_string());
        assert_eq!(simple.needs(), DataNeeds::PRIVATE_RAM.union(DataNeeds::GPU));
        // Columns are not on screen without their tab.
        set_list(&mut simple, Area::Tabs, &["services"]);
        assert_eq!(simple.needs(), DataNeeds::SERVICES);
    }

    #[test]
    fn reserved_ids_are_never_reused() {
        let layout = {
            let mut set = LayoutSet::built_ins();
            set.switch("simple");
            set.active().clone()
        };
        let mut set =
            LayoutSet::from_parts(vec![layout], "simple", strings(&["layout-1", "full"])).unwrap();
        assert_eq!(set.create_from_active(), "layout-2");
        set.restore_missing_built_ins();
        assert!(set.layouts().iter().all(|layout| layout.id != "full"));
        assert_eq!(by_id(&set, "full-2").built_in, Some(BuiltIn::Full));
    }

    #[test]
    fn layouts_can_be_reordered() {
        let mut set = LayoutSet::built_ins();
        set.move_layout("gaming", 0);
        let order: Vec<&str> = set.layouts().iter().map(|l| l.id.as_str()).collect();
        assert_eq!(order, ["gaming", "full", "simple"]);
        assert_eq!(set.active().id, "full");
    }
}
