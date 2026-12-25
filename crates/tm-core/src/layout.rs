//! Named layouts: which parts are shown, in which order, and the rules for
//! editing them.

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use crate::parts::{Area, BuiltIn, CATALOG_REVISION, DataNeeds, PartSpec, catalog, part};

/// Columns that tell rows apart. At least one always stays visible.
const IDENTITY_COLUMNS: [&str; 3] = ["name", "process_name", "pid"];
/// Columns that start with the highest value first.
const DESCENDING_COLUMNS: [&str; 6] = ["cpu", "ram", "ram_full", "disk", "network", "gpu"];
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

/// What a layout shows. Part lists may hold IDs this version does not know;
/// they are ignored for display and kept for newer versions.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutContent {
    pub tabs: Vec<String>,
    pub columns: Vec<String>,
    pub toolbar: Vec<String>,
    pub menu: Vec<String>,
    /// Only widths the user changed.
    pub widths: BTreeMap<String, f32>,
    pub name_auto_grow: bool,
    pub sort: SavedSort,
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
        let mut columns = ids(Area::Columns);
        if which == BuiltIn::Gaming {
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
            tabs: ids(Area::Tabs),
            columns,
            toolbar: ids(Area::Toolbar),
            menu: ids(Area::Menu),
            widths: BTreeMap::new(),
            name_auto_grow: true,
            sort: SavedSort::natural("cpu"),
        }
    }

    pub fn parts(&self, area: Area) -> &[String] {
        match area {
            Area::Tabs => &self.tabs,
            Area::Columns => &self.columns,
            Area::Toolbar => &self.toolbar,
            Area::Menu => &self.menu,
        }
    }

    fn parts_mut(&mut self, area: Area) -> &mut Vec<String> {
        match area {
            Area::Tabs => &mut self.tabs,
            Area::Columns => &mut self.columns,
            Area::Toolbar => &mut self.toolbar,
            Area::Menu => &mut self.menu,
        }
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

    /// Data this layout can put on screen. A tab counts even when it is not
    /// the open one, so its graphs keep their history.
    pub fn needs(&self) -> DataNeeds {
        let mut parts = self.visible(Area::Tabs);
        if self.shows(Area::Tabs, "processes") {
            parts.extend(self.visible(Area::Columns));
        }
        parts
            .iter()
            .fold(DataNeeds::NONE, |needs, part| needs.union(part.needs))
    }

    /// Repair content that could not be displayed safely.
    fn normalize(&mut self) {
        for area in Area::ALL {
            let mut seen = HashSet::new();
            self.parts_mut(area).retain(|id| seen.insert(id.clone()));
        }
        if self.visible(Area::Tabs).is_empty() {
            self.tabs.insert(0, "processes".to_string());
        }
        if !self.columns.iter().any(|id| is_identity(id)) {
            self.columns.insert(0, "name".to_string());
        }
        self.repair_sort();
    }

    /// Sorting by a column nobody can see is confusing, so fall back to CPU,
    /// then to the first column.
    fn repair_sort(&mut self) {
        if self.shows(Area::Columns, &self.sort.column) {
            return;
        }
        let column = if self.shows(Area::Columns, "cpu") {
            "cpu"
        } else {
            self.visible(Area::Columns)
                .first()
                .map_or("name", |column| column.id)
        };
        self.sort = SavedSort::natural(column);
    }
}

fn is_identity(id: &str) -> bool {
    IDENTITY_COLUMNS.contains(&id)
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
            content: LayoutContent::built_in(which),
            original: None,
        }
    }
}

/// Why an edit was refused. `Display` gives the text shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    LastTab,
    LastIdentityColumn,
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
        Some(Self {
            layouts,
            active,
            reserved,
        })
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
        let revision = source.revision;
        let id = (1..)
            .map(|number| format!("layout-{number}"))
            .find(|id| self.id_is_free(id))
            .expect("an unused number always exists");
        let name = self.free_name(NEW_LAYOUT_NAME);
        self.layouts.push(Layout {
            id: id.clone(),
            name,
            built_in: None,
            edited: false,
            revision,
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
        let layout = self.active_mut();
        if !layout.content.shows(area, id) {
            return Ok(());
        }
        let visible = layout.content.visible(area);
        if area == Area::Tabs && visible.len() == 1 {
            return Err(LayoutError::LastTab);
        }
        if area == Area::Columns
            && is_identity(id)
            && visible.iter().filter(|part| is_identity(part.id)).count() == 1
        {
            return Err(LayoutError::LastIdentityColumn);
        }
        layout.content.parts_mut(area).retain(|shown| shown != id);
        layout.content.repair_sort();
        layout.edited = true;
        Ok(())
    }

    /// Add a part to the end of its area.
    pub fn show(&mut self, area: Area, id: &str) {
        let layout = self.active_mut();
        if part(area, id).is_none() || layout.content.shows(area, id) {
            return;
        }
        layout.content.parts_mut(area).push(id.to_string());
        layout.edited = true;
    }

    /// Move a part to a position counted among the visible parts. Unknown
    /// parts keep their place after the part before them.
    pub fn move_part(&mut self, area: Area, id: &str, to_visible_index: usize) {
        let layout = self.active_mut();
        if !layout.content.shows(area, id) {
            return;
        }
        let before = layout.content.parts(area).to_vec();
        let ids = layout.content.parts_mut(area);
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
        if *ids != before {
            layout.edited = true;
        }
    }

    pub fn set_width(&mut self, column: &str, width: f32) {
        self.active_mut()
            .content
            .widths
            .insert(column.to_string(), width);
    }

    pub fn set_name_auto_grow(&mut self, on: bool) {
        self.active_mut().content.name_auto_grow = on;
    }

    pub fn set_sort(&mut self, sort: SavedSort) {
        self.active_mut().content.sort = sort;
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

    /// Hidden parts that arrived after this layout was last brought up to date.
    pub fn new_parts(&self) -> Vec<&'static PartSpec> {
        let layout = self.active();
        catalog()
            .iter()
            .filter(|part| {
                part.since > layout.revision && !layout.content.shows(part.area, part.id)
            })
            .collect()
    }

    pub fn mark_parts_seen(&mut self) {
        self.active_mut().revision = CATALOG_REVISION;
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
                ..current
            };
            layout.content.repair_sort();
            layout.revision = revision;
        }
    }

    fn id_is_free(&self, id: &str) -> bool {
        !self.reserved.iter().any(|reserved| reserved == id)
            && !self.layouts.iter().any(|layout| layout.id == id)
    }

    fn free_name(&self, base: &str) -> String {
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
        assert_eq!(ids(BuiltIn::Simple, Area::Menu).len(), 8);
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
        layout.content.columns = strings(&["name", "future", "cpu", "ram"]);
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
        layout.content.tabs = strings(&["future"]);
        layout.content.columns = strings(&["cpu", "cpu", "future"]);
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
            needs: DataNeeds::NONE,
            built_ins: &[BuiltIn::Full, BuiltIn::Gaming],
            since: 2,
        });
        let mut set = LayoutSet::built_ins();
        set.set_width("cpu", 99.0);
        set.set_sort(sort("name", false));
        let user = set.create_from_active();
        set.switch("gaming");
        set.hide(Area::Columns, "gpu").unwrap();

        set.apply_update(&updated, 2);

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
        assert_eq!(full.content.widths.get("cpu"), Some(&99.0));
        assert_eq!(full.content.sort, sort("name", false));
        assert_eq!(full.revision, 2);
        assert_eq!(by_id(&set, "gaming").revision, 1);
    }

    #[test]
    fn hidden_parts_from_a_newer_catalog_are_new_until_seen() {
        let mut layout = LayoutSet::built_ins().active().clone();
        layout.revision = 0;
        layout.edited = true;
        let mut set = LayoutSet::from_parts(vec![layout], "full", Vec::new()).unwrap();
        let new: Vec<&str> = set.new_parts().iter().map(|part| part.id).collect();
        assert_eq!(new, ["process_name", "command_line", "ram_full"]);
        set.mark_parts_seen();
        assert!(set.new_parts().is_empty());
    }

    #[test]
    fn width_and_sort_changes_do_not_count_as_editing() {
        let mut set = LayoutSet::built_ins();
        set.set_width("cpu", 90.0);
        set.set_name_auto_grow(false);
        set.set_sort(sort("name", false));
        assert!(!set.active().edited);
        set.hide(Area::Columns, "gpu").unwrap();
        assert!(set.active().edited);
        set.reset_active();
        assert!(!set.active().edited);
        assert!(set.active().content.widths.is_empty());
    }

    #[test]
    fn needs_follow_what_is_shown() {
        assert_eq!(
            LayoutContent::built_in(BuiltIn::Full).needs(),
            DataNeeds::ALL
        );
        let mut simple = LayoutContent::built_in(BuiltIn::Simple);
        simple.tabs = strings(&["processes"]);
        assert_eq!(simple.needs(), DataNeeds::PRIVATE_RAM);
        // Columns are not on screen without their tab.
        simple.tabs = strings(&["services"]);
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
