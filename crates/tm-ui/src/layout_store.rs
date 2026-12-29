//! Saves each layout as its own JSON file.
//!
//! A file Oxet cannot read is never written to or deleted, and a save goes to
//! a temporary file first so an interruption cannot damage the last version.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tm_core::{
    Area, BuiltIn, CATALOG_REVISION, DeviceKind, DeviceRef, DeviceSetup, GraphSize, GroupBy,
    Layout, LayoutContent, LayoutError, LayoutSet, ListSide, PerformanceSetup, SavedSort, Side,
    TabBar, TabStyle, catalog, device_aliases, part,
};

use crate::format::{MAX_FILE, Mistake, WIDTHS, check, layout_shape, merge, without_mark};

const FILE_VERSION: u32 = 1;
const MAX_NAME_CHARS: usize = 30;
const MAX_LAYOUTS: usize = 50;
/// Files that are looked at. Oxet's own layouts are always among them.
const MAX_FILES: usize = 200;

/// Where the layout switcher is shown. Applies to every layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SwitcherPosition {
    #[default]
    Sidebar,
    Title,
    Tabs,
}

impl SwitcherPosition {
    pub const ALL: [Self; 3] = [Self::Sidebar, Self::Title, Self::Tabs];

    pub fn pref_value(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::Title => "title",
            Self::Tabs => "tabs",
        }
    }

    pub fn from_pref(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|position| position.pref_value() == value)
            .unwrap_or_default()
    }
}

/// Column order and default widths of the fixed table in v0.1.1.
const LEGACY_COLUMNS: [(&str, f32); 8] = [
    ("name", 420.0),
    ("status", 124.0),
    ("publisher", 170.0),
    ("cpu", 76.0),
    ("ram", 88.0),
    ("disk", 88.0),
    ("network", 88.0),
    ("gpu", 66.0),
];

/// Table settings saved by v0.1.1, carried into the Full layout once.
#[derive(Debug, Clone, PartialEq)]
pub struct LegacyTable {
    pub widths: [f32; 8],
    pub name_auto_grow: bool,
    pub sort_column: usize,
    pub sort_descending: bool,
}

impl Default for LegacyTable {
    fn default() -> Self {
        Self {
            widths: LEGACY_COLUMNS.map(|(_, width)| width),
            name_auto_grow: true,
            sort_column: 3,
            sort_descending: true,
        }
    }
}

impl LegacyTable {
    /// `set` must have Full active.
    fn apply_to(&self, set: &mut LayoutSet) {
        for ((column, default), width) in LEGACY_COLUMNS.iter().zip(self.widths) {
            if width.is_finite() && (width - default).abs() > 0.01 {
                set.set_width(Area::Columns, column, width);
            }
        }
        set.set_name_auto_grow(self.name_auto_grow);
        if let Some((column, _)) = LEGACY_COLUMNS.get(self.sort_column) {
            set.set_sort(SavedSort {
                column: column.to_string(),
                descending: self.sort_descending,
            });
        }
    }
}

/// Settings every layout shared before v0.3. Layouts saved back then take them
/// over when they are loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedSettings {
    pub details_sort: SavedSort,
    pub view_all: bool,
    pub show_all_adapters: bool,
}

impl Default for SharedSettings {
    fn default() -> Self {
        Self {
            details_sort: SavedSort {
                column: "name".to_string(),
                descending: false,
            },
            view_all: false,
            show_all_adapters: false,
        }
    }
}

impl SharedSettings {
    fn apply_to(&self, content: &mut LayoutContent) {
        content.details_sort = self.details_sort.clone();
        content.performance.view_all = self.view_all;
        content.performance.show_all_adapters = self.show_all_adapters;
    }
}

#[derive(Serialize, Deserialize)]
struct LayoutFile {
    version: u32,
    id: String,
    name: String,
    built_in: Option<String>,
    edited: bool,
    revision: u32,
    /// Missing in files from v0.2, which kept one number for both.
    #[serde(default)]
    seen: Option<u32>,
    content: ContentFile,
    original: Option<ContentFile>,
}

#[derive(Serialize, Deserialize)]
struct ContentFile {
    tabs: Vec<String>,
    columns: Vec<String>,
    toolbar: Vec<String>,
    menu: Vec<String>,
    widths: BTreeMap<String, f32>,
    name_auto_grow: bool,
    sort_column: String,
    sort_descending: bool,
    /// Missing in files from before v0.4.
    #[serde(default)]
    group_by: String,
    /// The other pages. Missing in files from v0.2.
    #[serde(default)]
    pages: Option<PagesFile>,
}

/// Parts of the other pages, by area key.
#[derive(Serialize, Deserialize)]
struct PagesFile {
    #[serde(default)]
    parts: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    widths: BTreeMap<String, BTreeMap<String, f32>>,
    details_sort_column: String,
    details_sort_descending: bool,
    #[serde(default)]
    tab_side: String,
    #[serde(default)]
    tab_style: String,
    #[serde(default)]
    performance: Option<PerformanceFile>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct PerformanceFile {
    list_side: String,
    view_all: bool,
    show_all_adapters: bool,
    order: Vec<String>,
    hidden: BTreeSet<String>,
    added: BTreeSet<String>,
    hidden_kinds: Vec<String>,
    graph_size: BTreeMap<String, String>,
    /// Setups of single devices, by device ID.
    own: BTreeMap<String, DeviceFile>,
}

impl PerformanceFile {
    /// Turn names such as "Disk 0" into the IDs Oxet uses. IDs of devices
    /// this PC does not have right now are fine too. In a file from someone
    /// else, names of devices it does not have are left out.
    fn name_devices(&mut self, present: &[DeviceRef], sent: bool) -> Result<(), Mistake> {
        let devices = device_aliases(present);
        let id_of = |name: String| -> Result<Option<String>, Mistake> {
            let named = devices
                .iter()
                .find(|(alias, _)| alias.eq_ignore_ascii_case(name.trim()));
            match named {
                Some((_, device)) => Ok(Some(device.id.clone())),
                None if DeviceKind::of_device(&name).is_some() => Ok(Some(name)),
                None if sent => Ok(None),
                None => {
                    let known: Vec<&str> =
                        devices.iter().map(|(alias, _)| alias.as_str()).collect();
                    let name: String = tm_core::one_line(&name).chars().take(60).collect();
                    Err(Mistake::new(format!(
                        "There is no device \"{name}\". There are: {}.",
                        known.join(", ")
                    )))
                }
            }
        };
        let ids = |names: &mut dyn Iterator<Item = String>| -> Result<Vec<String>, Mistake> {
            names.filter_map(|name| id_of(name).transpose()).collect()
        };
        self.order = ids(&mut std::mem::take(&mut self.order).into_iter())?;
        self.hidden = BTreeSet::from_iter(ids(&mut std::mem::take(&mut self.hidden).into_iter())?);
        self.added = BTreeSet::from_iter(ids(&mut std::mem::take(&mut self.added).into_iter())?);
        self.own = std::mem::take(&mut self.own)
            .into_iter()
            .filter_map(|(name, setup)| {
                let id = id_of(name).transpose()?;
                Some(id.map(|id| (id, setup)))
            })
            .collect::<Result<_, Mistake>>()?;
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct DeviceFile {
    parts: BTreeMap<String, Vec<String>>,
    graph_size: String,
}

fn parts_by_key(lists: &BTreeMap<Area, Vec<String>>) -> BTreeMap<String, Vec<String>> {
    lists
        .iter()
        .map(|(area, parts)| (area.key().to_string(), parts.clone()))
        .collect()
}

impl From<&PerformanceSetup> for PerformanceFile {
    fn from(setup: &PerformanceSetup) -> Self {
        Self {
            list_side: setup.list_side.id().to_string(),
            view_all: setup.view_all,
            show_all_adapters: setup.show_all_adapters,
            order: setup.order.clone(),
            hidden: setup.hidden.clone(),
            added: setup.added.clone(),
            hidden_kinds: setup
                .hidden_kinds
                .iter()
                .map(|kind| kind.id().to_string())
                .collect(),
            graph_size: setup
                .graph_size
                .iter()
                .map(|(kind, size)| (kind.id().to_string(), size.id().to_string()))
                .collect(),
            own: setup
                .own
                .iter()
                .map(|(id, own)| {
                    let file = DeviceFile {
                        parts: parts_by_key(&own.lists),
                        graph_size: own.graph_size.id().to_string(),
                    };
                    (id.clone(), file)
                })
                .collect(),
        }
    }
}

impl From<PerformanceFile> for PerformanceSetup {
    fn from(file: PerformanceFile) -> Self {
        Self {
            list_side: ListSide::from_id(&file.list_side).unwrap_or_default(),
            view_all: file.view_all,
            show_all_adapters: file.show_all_adapters,
            order: file.order,
            hidden: file.hidden,
            added: file.added,
            hidden_kinds: file
                .hidden_kinds
                .iter()
                .filter_map(|id| DeviceKind::from_id(id))
                .collect(),
            graph_size: file
                .graph_size
                .iter()
                .filter_map(|(kind, size)| {
                    Some((DeviceKind::from_id(kind)?, GraphSize::from_id(size)?))
                })
                .collect(),
            own: file
                .own
                .into_iter()
                .map(|(id, own)| {
                    let setup = DeviceSetup {
                        lists: own
                            .parts
                            .into_iter()
                            .filter_map(|(key, parts)| Some((Area::from_key(&key)?, parts)))
                            .collect(),
                        graph_size: GraphSize::from_id(&own.graph_size).unwrap_or_default(),
                    };
                    (id, setup)
                })
                .collect(),
        }
    }
}

/// Areas with a field of their own in [`ContentFile`].
const FIRST_AREAS: [Area; 4] = [Area::Tabs, Area::Columns, Area::Toolbar, Area::Menu];

impl From<&LayoutContent> for ContentFile {
    fn from(content: &LayoutContent) -> Self {
        let list = |area| content.parts(area).to_vec();
        Self {
            tabs: list(Area::Tabs),
            columns: list(Area::Columns),
            toolbar: list(Area::Toolbar),
            menu: list(Area::Menu),
            widths: content
                .widths
                .get(&Area::Columns)
                .cloned()
                .unwrap_or_default(),
            name_auto_grow: content.name_auto_grow,
            sort_column: content.sort.column.clone(),
            sort_descending: content.sort.descending,
            group_by: content.group_by.id().to_string(),
            pages: Some(PagesFile {
                parts: content
                    .lists
                    .iter()
                    .filter(|(area, _)| !FIRST_AREAS.contains(area))
                    .map(|(area, parts)| (area.key().to_string(), parts.clone()))
                    .collect(),
                widths: content
                    .widths
                    .iter()
                    .filter(|(area, _)| **area != Area::Columns)
                    .map(|(area, widths)| (area.key().to_string(), widths.clone()))
                    .collect(),
                details_sort_column: content.details_sort.column.clone(),
                details_sort_descending: content.details_sort.descending,
                tab_side: content.tab_bar.side.id().to_string(),
                tab_style: content.tab_bar.style.id().to_string(),
                performance: Some((&content.performance).into()),
            }),
        }
    }
}

impl ContentFile {
    fn into_content(self, shared: &SharedSettings) -> LayoutContent {
        let mut content = LayoutContent {
            lists: BTreeMap::from([
                (Area::Tabs, self.tabs),
                (Area::Columns, self.columns),
                (Area::Toolbar, self.toolbar),
                (Area::Menu, self.menu),
            ]),
            widths: BTreeMap::from([(Area::Columns, self.widths)]),
            name_auto_grow: self.name_auto_grow,
            sort: SavedSort {
                column: self.sort_column,
                descending: self.sort_descending,
            },
            group_by: GroupBy::from_id(&self.group_by).unwrap_or_default(),
            details_sort: SharedSettings::default().details_sort,
            tab_bar: TabBar::default(),
            performance: PerformanceSetup::default(),
        };
        // Lists that are missing are filled in by `LayoutSet::from_parts`.
        match self.pages {
            Some(pages) => {
                for (key, parts) in pages.parts {
                    if let Some(area) = Area::from_key(&key) {
                        content.lists.entry(area).or_insert(parts);
                    }
                }
                for (key, widths) in pages.widths {
                    if let Some(area) = Area::from_key(&key) {
                        content.widths.entry(area).or_insert(widths);
                    }
                }
                content.details_sort = SavedSort {
                    column: pages.details_sort_column,
                    descending: pages.details_sort_descending,
                };
                if let Some(performance) = pages.performance {
                    content.performance = performance.into();
                }
                content.tab_bar = TabBar {
                    side: Side::from_id(&pages.tab_side).unwrap_or_default(),
                    style: TabStyle::from_id(&pages.tab_style).unwrap_or_default(),
                };
            }
            None => shared.apply_to(&mut content),
        }
        content.widths.retain(|_, widths| !widths.is_empty());
        content
    }
}

impl From<&Layout> for LayoutFile {
    fn from(layout: &Layout) -> Self {
        Self {
            version: FILE_VERSION,
            id: layout.id.clone(),
            name: layout.name.clone(),
            built_in: layout.built_in.map(|which| which.id().to_string()),
            edited: layout.edited,
            revision: layout.revision,
            seen: Some(layout.seen),
            content: (&layout.content).into(),
            original: layout.original.as_ref().map(Into::into),
        }
    }
}

impl LayoutFile {
    fn into_layout(self, shared: &SharedSettings) -> Layout {
        let file = self;
        let name: String = file.name.trim().chars().take(MAX_NAME_CHARS).collect();
        Layout {
            name: if name.is_empty() {
                file.id.clone()
            } else {
                name
            },
            built_in: file.built_in.and_then(|id| {
                BuiltIn::ALL
                    .into_iter()
                    .find(|which| which.id() == id.as_str())
            }),
            id: file.id,
            edited: file.edited,
            revision: file.revision,
            seen: file.seen.unwrap_or(file.revision),
            content: file.content.into_content(shared),
            original: file.original.map(|file| file.into_content(shared)),
        }
    }
}

/// Layouts read at startup.
pub struct Loaded {
    pub set: LayoutSet,
    /// Names of files that could not be read. They are left untouched.
    pub damaged: Vec<String>,
}

/// What happened to the files without Oxet.
#[derive(Debug, Default)]
pub(crate) struct Outside {
    /// Changed and new layouts, ready to show.
    pub layouts: Vec<Layout>,
    pub mistakes: Vec<(String, Mistake)>,
    /// Names of layouts the person changed as well. Theirs stay.
    pub kept: Vec<String>,
    /// Names of layouts whose files are gone. They are written again.
    pub deleted: Vec<String>,
    /// A file could not be read yet, because someone is still writing it.
    pub busy: bool,
}

/// A file as it is now.
pub(crate) enum Found {
    Text(String),
    Unusable(Mistake),
    Missing,
    /// Another program is using it.
    Busy,
}

pub(crate) fn read_file(path: &Path) -> Found {
    const SHARING_VIOLATION: i32 = 32;
    let length = match fs::metadata(path) {
        Ok(file) if file.is_file() => file.len(),
        _ => return Found::Missing,
    };
    if length > MAX_FILE {
        return Found::Unusable(Mistake::new("The file is larger than 1 MB."));
    }
    match fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Found::Text(text),
            Err(_) => Found::Unusable(Mistake::new("Save the file as UTF-8.")),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Found::Missing,
        Err(error) if error.raw_os_error() == Some(SHARING_VIOLATION) => Found::Busy,
        Err(error) => Found::Unusable(Mistake::new(format!("The file cannot be read: {error}"))),
    }
}

/// Move a file Oxet cannot use out of the way, where nothing reads it.
pub(crate) fn set_aside(path: &Path) -> io::Result<()> {
    let name = path.as_os_str().to_string_lossy();
    let free = std::iter::once(format!("{name}.damaged"))
        .chain((2..).map(|number| format!("{name}.damaged-{number}")))
        .find(|path| !Path::new(path).exists())
        .expect("an unused number always exists");
    fs::rename(path, free)
}

pub struct LayoutStore {
    dir: PathBuf,
    /// Files this store has read or written, so nothing else is ever deleted.
    known: BTreeSet<String>,
    /// Text of each file as Oxet last read or wrote it. A file with another
    /// text was changed by someone else.
    written: HashMap<String, String>,
    /// Texts with a mistake that was already named.
    refused: HashMap<String, String>,
    /// The folder has too many files, which was already said.
    crowded: bool,
    /// A layout was not saved, because someone else changed its file.
    waiting: bool,
    /// Look for changes by others, and never write over them unseen.
    pub(crate) shared: bool,
}

impl LayoutStore {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            known: BTreeSet::new(),
            written: HashMap::new(),
            refused: HashMap::new(),
            crowded: false,
            waiting: false,
            shared: false,
        }
    }

    pub fn default_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Oxet")
            .join("Task Manager")
            .join("layouts")
    }

    /// Read every layout. With no layout files at all, this is the first start
    /// and the built-in layouts take over the old table settings.
    pub fn load(
        &mut self,
        order: &[String],
        active: &str,
        legacy: &LegacyTable,
        shared: &SharedSettings,
    ) -> Loaded {
        let files = layout_files(&self.dir);
        if files.is_empty() {
            let mut set = LayoutSet::built_ins();
            legacy.apply_to(&mut set);
            set.adopt_shared(|content| shared.apply_to(content));
            set.switch(active);
            return Loaded {
                set,
                damaged: Vec::new(),
            };
        }

        let mut layouts = Vec::new();
        let mut damaged = Vec::new();
        let mut reserved = Vec::new();
        for stem in files {
            match self.read(&stem, shared) {
                Some((layout, text)) => {
                    self.written.insert(stem.clone(), text);
                    self.known.insert(stem);
                    layouts.push(layout);
                }
                None => {
                    damaged.push(format!("{stem}.json"));
                    // Windows file names ignore case.
                    reserved.push(stem.to_lowercase());
                }
            }
        }
        let mut set = arrange(layouts, order, active, reserved.clone())
            .unwrap_or_else(|| LayoutSet::built_ins_reserving(reserved));
        set.apply_update(catalog(), CATALOG_REVISION);
        Loaded { set, damaged }
    }

    fn read(&self, stem: &str, shared: &SharedSettings) -> Option<(Layout, String)> {
        if !is_valid_id(stem) {
            return None;
        }
        let text = fs::read_to_string(self.path(stem)).ok()?;
        Some((parse(stem, &text, shared)?, text))
    }

    /// The layouts as they were when Oxet last saved them, from the texts it
    /// kept. Changes made since then show up in [`Self::outside`].
    pub(crate) fn load_kept(
        &mut self,
        texts: &BTreeMap<String, String>,
        order: &[String],
        active: &str,
        shared: &SharedSettings,
    ) -> Option<LayoutSet> {
        let layouts = texts
            .iter()
            .map(|(id, text)| parse(id, text, shared).filter(|_| is_valid_id(id)))
            .collect::<Option<Vec<_>>>()?;
        let mut set = arrange(layouts, order, active, Vec::new())?;
        set.apply_update(catalog(), CATALOG_REVISION);
        self.known = texts.keys().cloned().collect();
        self.written = texts.clone().into_iter().collect();
        Some(set)
    }

    /// Texts to keep for [`Self::load_kept`].
    pub(crate) fn texts(&self) -> BTreeMap<String, String> {
        self.written.clone().into_iter().collect()
    }

    /// Find what others did to the files since Oxet last read or wrote them.
    /// Each change and each mistake is found once.
    pub(crate) fn outside(&mut self, set: &LayoutSet, present: &[DeviceRef]) -> Outside {
        let mut found = Outside::default();
        let mut crowd = None;
        // Names of new layouts count too.
        let mut after = set.clone();
        let mut stems = layout_files(&self.dir);
        let crowded = stems.len() > MAX_FILES;
        if crowded {
            let own = |stem: &String| self.known.contains(stem);
            stems.sort_by_key(|stem| !own(stem));
            stems.truncate(MAX_FILES);
            if !std::mem::replace(&mut self.crowded, true) {
                crowd = Some((
                    "layouts".to_string(),
                    Mistake::new(format!(
                        "The folder has more than {MAX_FILES} files, so some were not read."
                    )),
                ));
            }
        } else {
            self.crowded = false;
        }
        for stem in &stems {
            let path = self.path(stem);
            let (text, unusable) = match read_file(&path) {
                Found::Text(text) => (text, None),
                Found::Unusable(mistake) => (mistake.message.clone(), Some(mistake)),
                Found::Missing => continue,
                Found::Busy => {
                    found.busy = true;
                    continue;
                }
            };
            if unusable.is_none() && self.written.get(stem) == Some(&text) {
                self.refused.remove(stem);
                continue;
            }
            if self.refused.get(stem) == Some(&text) {
                continue;
            }
            let current = set.layouts().iter().find(|layout| layout.id == *stem);
            let changed_here = current.filter(|layout| {
                let saved = self.written.get(stem);
                saved.is_some_and(|saved| !saved_as(layout, saved))
            });
            if let Some(layout) = changed_here {
                found.kept.push(layout.name.clone());
                if unusable.is_none() {
                    // Seen, so the next save may replace it.
                    self.written.insert(stem.clone(), text);
                }
                continue;
            }
            let result = match unusable {
                Some(mistake) => Err(mistake),
                None => from_outside(stem, &text, current, &after, present, None),
            };
            match result {
                Ok(layout) => {
                    after.restore(layout.clone());
                    found.layouts.push(layout);
                    self.known.insert(stem.clone());
                    self.refused.remove(stem);
                    self.written.insert(stem.clone(), text);
                }
                Err(mistake) => {
                    self.refused.insert(stem.clone(), text);
                    found.mistakes.push((format!("{stem}.json"), mistake));
                }
            }
        }
        found.mistakes.extend(crowd);
        for layout in set.layouts() {
            let gone = !stems.contains(&layout.id) && !self.path(&layout.id).exists();
            if gone && self.written.remove(&layout.id).is_some() {
                found.deleted.push(layout.name.clone());
            }
        }
        found
    }

    /// A new layout from a file that someone sent. `name` is that of the
    /// file, for a layout without one. Nothing is saved yet.
    pub(crate) fn read_sent(
        &self,
        name: &str,
        text: &str,
        set: &LayoutSet,
        present: &[DeviceRef],
    ) -> Result<Layout, Mistake> {
        let value = serde_json::from_str::<serde_json::Value>(without_mark(text));
        let valid = value.is_ok();
        if value.is_ok_and(|value| value.get("content").is_none()) {
            return Err(Mistake::new(
                "This is not a layout, because there is no \"content\" in it.",
            ));
        }
        check(text, &layout_shape(), &BTreeSet::new()).map_err(|mut mistake| {
            // It uses something that this version does not know.
            if valid {
                mistake
                    .message
                    .push_str(" If it was made with a newer Oxet, update this one first.");
            }
            mistake
        })?;
        let id = set.free_id(|id| self.path(id).exists());
        from_outside(&id, text, None, set, present, Some(name))
    }

    pub(crate) fn has_waiting(&self) -> bool {
        self.waiting
    }

    /// Whether a file may be written: nobody else changed it unseen. One with
    /// a mistake is moved aside, because the person changed the layout here.
    fn may_write(&self, id: &str) -> io::Result<bool> {
        if !self.shared {
            return Ok(true);
        }
        let path = self.path(id);
        match read_file(&path) {
            Found::Missing => Ok(true),
            Found::Text(text) if self.written.get(id) == Some(&text) => Ok(true),
            Found::Text(text) if self.refused.get(id) == Some(&text) => {
                set_aside(&path).map(|()| true)
            }
            Found::Unusable(mistake) if self.refused.get(id) == Some(&mistake.message) => {
                set_aside(&path).map(|()| true)
            }
            _ => Ok(false),
        }
    }

    /// Write changed layouts. With `prune`, also delete the files of layouts
    /// that no longer exist. A layout that cannot be written does not stop the
    /// others; the first error is returned at the end.
    pub fn save(&mut self, set: &LayoutSet, prune: bool) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        self.waiting = false;
        let mut result = Ok(());
        for layout in set.layouts() {
            if !is_valid_id(&layout.id) || set.reserved_ids().contains(&layout.id) {
                continue;
            }
            let text = serde_json::to_string_pretty(&LayoutFile::from(layout))?;
            if self.written.get(&layout.id) == Some(&text) && self.path(&layout.id).is_file() {
                continue;
            }
            match self.may_write(&layout.id) {
                Ok(true) => {}
                // Looked at first. A later save writes it.
                Ok(false) => {
                    self.waiting = true;
                    continue;
                }
                Err(error) => {
                    result = result.and(Err(error));
                    continue;
                }
            }
            if let Err(error) = write_safely(&self.path(&layout.id), &text) {
                result = result.and(Err(error));
                continue;
            }
            self.refused.remove(&layout.id);
            self.known.insert(layout.id.clone());
            self.written.insert(layout.id.clone(), text);
        }
        if prune {
            let gone: Vec<String> = self
                .known
                .iter()
                .filter(|id| !set.layouts().iter().any(|layout| layout.id == **id))
                .cloned()
                .collect();
            for id in gone {
                match fs::remove_file(self.path(&id)) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => {
                        result = result.and(Err(error));
                    }
                    _ => {
                        self.known.remove(&id);
                        self.written.remove(&id);
                    }
                }
            }
        }
        result
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }
}

/// Read a layout Oxet saved itself.
fn parse(stem: &str, text: &str, shared: &SharedSettings) -> Option<Layout> {
    let file: LayoutFile = serde_json::from_str(without_mark(text)).ok()?;
    (file.version == FILE_VERSION && file.id == stem).then(|| file.into_layout(shared))
}

fn arrange(
    mut layouts: Vec<Layout>,
    order: &[String],
    active: &str,
    reserved: Vec<String>,
) -> Option<LayoutSet> {
    layouts.sort_by_key(|layout| {
        let position = order.iter().position(|id| *id == layout.id);
        (position.unwrap_or(usize::MAX), layout.name.to_lowercase())
    });
    LayoutSet::from_parts(layouts, active, reserved)
}

fn text_of(layout: &Layout) -> Option<String> {
    serde_json::to_string_pretty(&LayoutFile::from(layout)).ok()
}

/// Whether a layout is still what its file said, however that was written.
fn saved_as(layout: &Layout, saved: &str) -> bool {
    text_of(layout).as_deref() == Some(saved)
        || parse(&layout.id, saved, &SharedSettings::default())
            .is_some_and(|saved| saved.content.repaired() == layout.content)
}

/// Parts Oxet does not know, such as those of a newer version.
fn unknown_parts(layout: &Layout) -> BTreeSet<String> {
    let own = layout.content.performance.own.values();
    let lists = own.flat_map(|setup| &setup.lists);
    lists
        .chain(&layout.content.lists)
        .flat_map(|(area, ids)| ids.iter().filter(|id| part(*area, id).is_none()))
        .cloned()
        .collect()
}

/// A layout for someone else, and what is not in it.
pub(crate) struct ToShare {
    pub text: String,
    pub commands: bool,
    pub devices: bool,
}

pub(crate) fn to_share(layout: &Layout) -> serde_json::Result<ToShare> {
    #[derive(Serialize)]
    struct File<'a> {
        version: u32,
        name: &'a str,
        content: ContentFile,
    }
    let shared = layout.content.for_others();
    let mut content = shared.content;
    for widths in content.widths.values_mut() {
        widths.retain(|_, width| WIDTHS.contains(&f64::from(*width)));
    }
    let file = File {
        version: FILE_VERSION,
        name: &tm_core::one_line(&layout.name),
        content: (&content).into(),
    };
    Ok(ToShare {
        text: serde_json::to_string_pretty(&file)?,
        commands: shared.commands,
        devices: shared.devices,
    })
}

/// A name for a file without one: `my-layout` becomes "My layout".
fn name_from(stem: &str) -> String {
    let words = tm_core::one_line(stem).replace('-', " ").trim().to_string();
    let mut letters = words.chars();
    let name: String = match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => "Layout".to_string(),
    };
    name.chars().take(MAX_NAME_CHARS).collect()
}

/// A layout from a file someone else wrote. What the file leaves out stays as
/// it is now, or is as in Full for a new layout. `sent` is the name of a file
/// from another PC, whose devices and commands are not those of this one.
fn from_outside(
    stem: &str,
    text: &str,
    current: Option<&Layout>,
    set: &LayoutSet,
    present: &[DeviceRef],
    sent: Option<&str>,
) -> Result<Layout, Mistake> {
    if !is_valid_id(stem) {
        return Err(Mistake::new(
            "Use only small letters a to z, numbers and - in the name of the file.",
        ));
    }
    let shape = layout_shape();
    let kept = current.map(unknown_parts).unwrap_or_default();
    let value = check(text, &shape, &kept)?;
    let named = value.get("name").and_then(|name| name.as_str());
    let refused = |error: LayoutError| Mistake::new(error.to_string());

    let base = match current {
        Some(layout) => layout.clone(),
        None if set.layouts().len() >= MAX_LAYOUTS => {
            return Err(Mistake::new(format!(
                "There are already {MAX_LAYOUTS} layouts."
            )));
        }
        None => Layout {
            id: stem.to_string(),
            name: set.free_name(&name_from(sent.unwrap_or(stem))),
            built_in: None,
            edited: false,
            revision: CATALOG_REVISION,
            seen: CATALOG_REVISION,
            content: LayoutContent::built_in(BuiltIn::Full),
            original: None,
        },
    };
    let mut layout = base.clone();
    if let Some(name) = named {
        let name = name.trim();
        if name.is_empty() {
            return Err(refused(LayoutError::EmptyName));
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(refused(LayoutError::NameTooLong));
        }
        if name != tm_core::one_line(name) {
            return Err(Mistake::new(
                "Use a name on one line, without hidden characters.",
            ));
        }
        let taken = set
            .layouts()
            .iter()
            .any(|other| other.id != layout.id && other.name.to_lowercase() == name.to_lowercase());
        layout.name = match (taken, current) {
            (false, _) => name.to_string(),
            // A copy often still has the name of its original.
            (true, None) => {
                let base: String = name.chars().take(MAX_NAME_CHARS - 4).collect();
                set.free_name(base.trim_end())
            }
            (true, Some(_)) => return Err(refused(LayoutError::NameTaken)),
        };
    }
    if let Some(content) = value.get("content") {
        let unreadable = |error: serde_json::Error| Mistake::new(error.to_string());
        let now = serde_json::to_value(ContentFile::from(&base.content)).map_err(unreadable)?;
        let crate::format::Shape::Object(fields) = &shape else {
            unreachable!("a layout is an object")
        };
        let content = merge(
            now,
            content.clone(),
            crate::format::shape_of(fields, "content"),
        );
        let mut file: ContentFile = serde_json::from_value(content).map_err(unreadable)?;
        if let Some(page) = file
            .pages
            .as_mut()
            .and_then(|pages| pages.performance.as_mut())
        {
            page.name_devices(present, sent.is_some())?;
        }
        let mut content = file.into_content(&SharedSettings::default());
        if sent.is_some() {
            // Before the repair, which would hide what is missing.
            if let Some(error) = content.problem(&[]) {
                return Err(refused(error));
            }
            content = content.for_others().content.with_a_device(present);
        }
        if let Some(error) = content.problem(present) {
            return Err(refused(error));
        }
        layout.content = content.repaired();
    }
    match current {
        Some(_) => layout.edited |= layout.content != base.content,
        None => layout.original = Some(layout.content.clone()),
    }
    Ok(layout)
}

/// Replace a file so that an interruption leaves the previous version whole.
pub(crate) fn write_safely(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(contents.as_ref())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
}

/// Sorted names of the `.json` files in the folder, without the extension.
fn layout_files(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut stems: Vec<String> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .filter_map(|path| Some(path.file_stem()?.to_string_lossy().into_owned()))
        .collect();
    stems.sort();
    stems
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use tm_core::{DeviceRef, Scope};

    /// Unique folder that is removed when the test ends.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "oxet-layouts-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn store(&self) -> LayoutStore {
            LayoutStore::new(self.0.clone())
        }

        fn write(&self, name: &str, text: &str) {
            fs::create_dir_all(&self.0).unwrap();
            fs::write(self.0.join(name), text).unwrap();
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
            let _ = fs::remove_file(&self.0);
        }
    }

    fn ids(set: &LayoutSet) -> Vec<String> {
        set.layouts()
            .iter()
            .map(|layout| layout.id.clone())
            .collect()
    }

    #[test]
    fn layouts_survive_a_round_trip() {
        let dir = TempDir::new();
        let mut set = dir
            .store()
            .load(
                &[],
                "full",
                &LegacyTable::default(),
                &SharedSettings::default(),
            )
            .set;
        set.hide(Area::Columns, "gpu").unwrap();
        set.move_part(Area::Columns, "cpu", 0);
        set.set_width(Area::Columns, "cpu", 91.5);
        set.set_name_auto_grow(false);
        set.set_sort(SavedSort {
            column: "name".to_string(),
            descending: false,
        });
        set.create_from_active();
        set.rename_active("Büro").unwrap();
        set.hide(Area::Tabs, "services").unwrap();
        set.move_layout("layout-1", 0);
        dir.store().save(&set, true).unwrap();

        // Pretend a newer version added a part.
        let text = dir
            .read("simple.json")
            .replace("\"ram\"", "\"ram\",\"future\"");
        dir.write("simple.json", &text);

        let loaded = dir.store().load(
            &ids(&set),
            "layout-1",
            &LegacyTable::default(),
            &SharedSettings::default(),
        );
        assert!(loaded.damaged.is_empty());
        assert_eq!(ids(&loaded.set), ["layout-1", "full", "simple", "gaming"]);
        assert_eq!(loaded.set.active(), set.active());
        assert_eq!(loaded.set.layouts()[1], set.layouts()[1]);
        assert_eq!(
            loaded.set.layouts()[2].content.parts(Area::Columns),
            ["name", "cpu", "ram", "future"]
        );
        dir.store().save(&loaded.set, true).unwrap();
        assert!(dir.read("simple.json").contains("future"));
    }

    /// A layout exactly as v0.2.0 saved it: GPU, Services, and two buttons
    /// hidden, one width changed, sorted by RAM.
    const V0_2_0_FULL: &str = r#"{
  "version": 1,
  "id": "full",
  "name": "Full",
  "built_in": "full",
  "edited": true,
  "revision": 1,
  "content": {
    "tabs": ["processes", "performance", "details"],
    "columns": ["name", "cpu", "status", "publisher", "pid", "ram", "disk", "network"],
    "toolbar": ["search", "run", "end", "network_activate"],
    "menu": ["end", "details"],
    "widths": { "publisher": 230.0 },
    "name_auto_grow": true,
    "sort_column": "ram",
    "sort_descending": true
  },
  "original": null
}"#;

    #[test]
    fn a_v0_2_0_layout_keeps_its_choices_and_gets_todays_pages() {
        let dir = TempDir::new();
        dir.write("full.json", V0_2_0_FULL);
        let shared = SharedSettings {
            details_sort: SavedSort {
                column: "threads".to_string(),
                descending: true,
            },
            view_all: true,
            show_all_adapters: true,
        };
        let loaded = dir
            .store()
            .load(&[], "full", &LegacyTable::default(), &shared);
        assert!(loaded.damaged.is_empty());
        let content = loaded.set.active().content.clone();
        assert_eq!(
            content.parts(Area::Tabs),
            ["processes", "performance", "details"]
        );
        assert_eq!(content.parts(Area::Columns)[1], "cpu");
        assert_eq!(content.parts(Area::Menu), ["end", "details"]);
        assert_eq!(content.width(Area::Columns, "publisher"), Some(230.0));
        assert_eq!(content.sort.column, "ram");
        assert_eq!(content.group_by, GroupBy::Type);
        assert_eq!(content.details_sort, shared.details_sort);
        assert!(content.performance.view_all && content.performance.show_all_adapters);
        for part in catalog().iter().filter(|part| part.since == 2) {
            assert!(content.shows(part.area, part.id), "{:?}", part.id);
        }

        // Once saved, the layout has its own sorting.
        dir.store().save(&loaded.set, true).unwrap();
        let again = dir.store().load(
            &[],
            "full",
            &LegacyTable::default(),
            &SharedSettings::default(),
        );
        assert_eq!(again.set.active().content, content);
    }

    #[test]
    fn changes_to_the_newer_pages_survive_a_round_trip() {
        let dir = TempDir::new();
        let mut set = LayoutSet::built_ins();
        for part in catalog()
            .iter()
            .filter(|part| part.area == Area::DetailsMenu)
        {
            set.hide(part.area, part.id).unwrap();
        }
        set.set_tab_bar(TabBar {
            side: Side::Right,
            style: TabStyle::Text,
        });
        let disk = DeviceRef {
            id: "disk:A".to_string(),
            kind: DeviceKind::Disk,
            extra: false,
        };
        let usb = DeviceRef {
            id: "disk:USB".to_string(),
            ..disk.clone()
        };
        let present = [disk, usb.clone()];
        set.move_device("disk:USB", 0, &present);
        set.hide_device("disk:A", &present).unwrap();
        set.hide_kind(DeviceKind::Gpu, &present).unwrap();
        set.show_device(&usb);
        set.set_graph_size(&Scope::Shared, DeviceKind::Cpu, GraphSize::Large);
        let only = Scope::Device("disk:A".to_string());
        set.hide_in(&only, Area::Numbers(DeviceKind::Disk), "model")
            .unwrap();
        set.set_performance(|page| page.list_side = ListSide::Bottom);
        set.set_group_by(GroupBy::StartedBy);
        set.move_part(Area::DetailsColumns, "path", 0);
        set.set_width(Area::DetailsColumns, "path", 400.0);
        set.set_width(Area::ServicesColumns, "name", 300.0);
        set.create_from_active();
        dir.store().save(&set, true).unwrap();
        let loaded = dir.store().load(
            &ids(&set),
            "layout-1",
            &LegacyTable::default(),
            &SharedSettings::default(),
        );
        assert_eq!(loaded.set, set);
        assert!(
            loaded
                .set
                .active()
                .content
                .parts(Area::DetailsMenu)
                .is_empty()
        );
    }

    #[test]
    fn first_start_carries_old_widths_and_sort_into_full() {
        let dir = TempDir::new();
        let mut legacy = LegacyTable::default();
        legacy.widths[4] = 140.0;
        legacy.name_auto_grow = false;
        legacy.sort_column = 4;
        legacy.sort_descending = false;
        let set = dir
            .store()
            .load(&[], "full", &legacy, &SharedSettings::default())
            .set;
        let full = &set.active().content;
        assert_eq!(full.widths[&Area::Columns].len(), 1);
        assert_eq!(full.width(Area::Columns, "ram"), Some(140.0));
        assert!(!full.name_auto_grow);
        assert_eq!(full.sort.column, "ram");
        assert!(!full.sort.descending);
        assert!(set.layouts()[1].content.widths.is_empty());
        assert_eq!(set.layouts()[1].content.sort.column, "cpu");
    }

    #[test]
    fn a_damaged_full_layout_is_never_overwritten() {
        let dir = TempDir::new();
        dir.write("full.json", "{oops");
        let mut store = dir.store();
        let loaded = store.load(
            &["full".to_string()],
            "full",
            &LegacyTable::default(),
            &SharedSettings::default(),
        );
        assert_eq!(loaded.damaged, ["full.json"]);
        assert_eq!(loaded.set.active().id, "full-2");
        assert_eq!(loaded.set.active().name, "Full");
        store.save(&loaded.set, true).unwrap();
        assert_eq!(dir.read("full.json"), "{oops");
        assert!(dir.0.join("full-2.json").is_file());
    }

    #[test]
    fn one_damaged_file_does_not_hide_the_others() {
        let dir = TempDir::new();
        dir.store().save(&LayoutSet::built_ins(), true).unwrap();
        dir.write("simple.json", "");
        let loaded = dir.store().load(
            &[],
            "gaming",
            &LegacyTable::default(),
            &SharedSettings::default(),
        );
        assert_eq!(loaded.damaged, ["simple.json"]);
        assert_eq!(ids(&loaded.set), ["full", "gaming"]);
        assert_eq!(loaded.set.active().id, "gaming");
    }

    #[test]
    fn files_that_do_not_match_their_name_or_version_are_damaged() {
        let dir = TempDir::new();
        dir.store().save(&LayoutSet::built_ins(), true).unwrap();
        let evil = dir.read("simple.json").replace("\"simple\"", "\"../evil\"");
        dir.write("simple.json", &evil);
        let newer = dir
            .read("gaming.json")
            .replace("\"version\": 1", "\"version\": 99");
        dir.write("gaming.json", &newer);
        dir.write("My Layout.json", &dir.read("full.json"));
        let mut store = dir.store();
        let loaded = store.load(
            &[],
            "full",
            &LegacyTable::default(),
            &SharedSettings::default(),
        );
        assert_eq!(
            loaded.damaged,
            ["My Layout.json", "gaming.json", "simple.json"]
        );
        assert_eq!(ids(&loaded.set), ["full"]);
        store.save(&loaded.set, true).unwrap();
        assert_eq!(dir.read("gaming.json"), newer);
    }

    #[test]
    fn deleted_layouts_stay_until_pruned() {
        let dir = TempDir::new();
        let mut store = dir.store();
        let mut set = store
            .load(
                &[],
                "full",
                &LegacyTable::default(),
                &SharedSettings::default(),
            )
            .set;
        store.save(&set, true).unwrap();
        set.switch("simple");
        set.delete_active().unwrap();
        store.save(&set, false).unwrap();
        assert!(dir.0.join("simple.json").is_file());
        store.save(&set, true).unwrap();
        assert!(!dir.0.join("simple.json").exists());
        let again = dir
            .store()
            .load(
                &[],
                "full",
                &LegacyTable::default(),
                &SharedSettings::default(),
            )
            .set;
        assert_eq!(ids(&again), ["full", "gaming"]);
    }

    #[test]
    fn files_added_while_running_are_not_deleted() {
        let dir = TempDir::new();
        let mut store = dir.store();
        let set = store
            .load(
                &[],
                "full",
                &LegacyTable::default(),
                &SharedSettings::default(),
            )
            .set;
        store.save(&set, true).unwrap();
        dir.write("layout-7.json", "copied in by hand");
        store.save(&set, true).unwrap();
        assert_eq!(dir.read("layout-7.json"), "copied in by hand");
    }

    #[test]
    fn a_failed_save_reports_an_error_and_can_be_retried() {
        let dir = TempDir::new();
        fs::write(&dir.0, "a file where the folder should be").unwrap();
        let mut store = dir.store();
        let set = LayoutSet::built_ins();
        assert!(store.save(&set, true).is_err());
        fs::remove_file(&dir.0).unwrap();
        store.save(&set, true).unwrap();
        assert!(dir.0.join("full.json").is_file());
    }

    #[test]
    fn one_unwritable_layout_does_not_stop_the_others() {
        let dir = TempDir::new();
        // A folder with the file's name cannot be replaced by a file.
        fs::create_dir_all(dir.0.join("full.json")).unwrap();
        let mut store = dir.store();
        assert!(store.save(&LayoutSet::built_ins(), true).is_err());
        assert!(dir.0.join("simple.json").is_file());
        assert!(dir.0.join("gaming.json").is_file());
    }

    #[test]
    fn a_leftover_temp_file_is_ignored() {
        let dir = TempDir::new();
        dir.store().save(&LayoutSet::built_ins(), true).unwrap();
        dir.write("full.json.tmp", "{half");
        let loaded = dir.store().load(
            &[],
            "full",
            &LegacyTable::default(),
            &SharedSettings::default(),
        );
        assert!(loaded.damaged.is_empty());
        assert_eq!(loaded.set.layouts().len(), 3);
    }

    /// A folder with the built-in layouts that others may change.
    fn shared() -> (TempDir, LayoutStore, LayoutSet) {
        let dir = TempDir::new();
        let mut store = dir.store();
        store.shared = true;
        let set = LayoutSet::built_ins();
        store.save(&set, true).unwrap();
        (dir, store, set)
    }

    fn shows(layout: &Layout, area: Area) -> Vec<&str> {
        layout
            .content
            .visible(area)
            .iter()
            .map(|part| part.id)
            .collect()
    }

    #[test]
    fn a_change_from_outside_is_found_once() {
        let (dir, mut store, mut set) = shared();
        let nothing = store.outside(&set, &[]);
        assert!(nothing.layouts.is_empty() && nothing.mistakes.is_empty());

        let text = dir.read("gaming.json").replace("\"gpu\",\n", "");
        assert_ne!(text, dir.read("gaming.json"));
        dir.write("gaming.json", &text);
        let found = store.outside(&set, &[]);
        let [gaming] = found.layouts.as_slice() else {
            panic!("{found:?}")
        };
        assert_eq!(shows(gaming, Area::Columns), ["name", "cpu", "ram"]);
        assert!(gaming.edited, "an update must not undo it");
        assert_eq!(gaming.built_in, Some(BuiltIn::Gaming));
        set.restore(gaming.clone());
        assert!(store.outside(&set, &[]).layouts.is_empty());
        store.save(&set, true).unwrap();
        assert!(
            store.outside(&set, &[]).layouts.is_empty(),
            "own saves do not count"
        );
    }

    #[test]
    fn a_short_file_is_a_new_layout() {
        let (dir, mut store, mut set) = shared();
        let text = r#"{ "version": 1, "name": "Stream", "content": {
            "tabs": ["processes", "performance"], "columns": ["name", "gpu"] } }"#;
        dir.write("my-stream.json", text);
        dir.write("no-name.json", "\u{feff}{}");
        dir.write("copy.json", &dir.read("gaming.json"));
        let found = store.outside(&set, &[]);
        assert!(found.mistakes.is_empty(), "{:?}", found.mistakes);
        let [copy, stream, no_name] = found.layouts.as_slice() else {
            panic!("{found:?}")
        };
        assert_eq!((copy.name.as_str(), copy.built_in), ("Gaming 2", None));
        assert_eq!(stream.name, "Stream");
        assert_eq!(shows(stream, Area::Columns), ["name", "gpu"]);
        assert!(stream.content.shows(Area::Toolbar, "search"), "as in Full");
        assert_eq!(stream.original.as_ref(), Some(&stream.content));
        assert_eq!(no_name.name, "No name");
        for layout in found.layouts {
            set.restore(layout);
        }
        assert_eq!(set.active().id, "full", "it is not opened");
        store.save(&set, true).unwrap();
        let again = dir.store().load(
            &ids(&set),
            "full",
            &LegacyTable::default(),
            &SharedSettings::default(),
        );
        assert_eq!(again.set, set);
    }

    #[test]
    fn what_a_file_leaves_out_stays_as_it_was() {
        let (dir, mut store, mut set) = shared();
        set.hide(Area::Toolbar, "run").unwrap();
        set.set_width(Area::Columns, "cpu", 99.0);
        set.set_group_by(GroupBy::Publisher);
        store.save(&set, true).unwrap();
        dir.write(
            "full.json",
            r#"{ "content": { "columns": ["name", "ram"] } }"#,
        );
        let found = store.outside(&set, &[]);
        let full = &found.layouts[0];
        assert_eq!(full.name, "Full");
        assert_eq!(shows(full, Area::Columns), ["name", "ram"]);
        assert!(!full.content.shows(Area::Toolbar, "run"));
        assert_eq!(full.content.width(Area::Columns, "cpu"), Some(99.0));
        assert_eq!(full.content.sort.column, "name", "CPU is hidden now");
        assert_eq!(full.content.group_by, GroupBy::Publisher);
    }

    #[test]
    fn mistakes_are_named_and_change_nothing() {
        let (dir, mut store, mut set) = shared();
        let disk = DeviceRef {
            id: "disk:A".to_string(),
            kind: DeviceKind::Disk,
            extra: false,
        };
        let cases = [
            ("{ \"content\": ", "not valid JSON"),
            (
                r#"{ "content": { "columns": ["name", "gpus"] } }"#,
                "Did you mean \"gpu\"?",
            ),
            (
                r#"{ "content": { "columns": ["cpu"] } }"#,
                "Keep Name, Process name or PID",
            ),
            (r#"{ "content": { "tabs": [] } }"#, "Keep at least one tab."),
            (
                r#"{ "content": { "pages": { "parts": { "services_columns": [] } } } }"#,
                "Keep Name, so services",
            ),
            (
                r#"{ "content": { "pages": { "performance": { "hidden": ["disk:A"] } } } }"#,
                "Keep at least one device.",
            ),
            (
                r#"{ "content": { "group_by": "publishers" } }"#,
                "Did you mean \"publisher\"?",
            ),
            (r#"{ "name": "Gaming" }"#, "already used"),
            (r#"{ "name": " " }"#, "Enter a name."),
            (r#"{ "name": "a\u202Eb" }"#, "hidden characters"),
            (
                r#"{ "name": "1234567890123456789012345678901" }"#,
                "30 characters",
            ),
        ];
        for (text, reason) in cases {
            dir.write("full.json", text);
            let found = store.outside(&set, std::slice::from_ref(&disk));
            let [(file, mistake)] = found.mistakes.as_slice() else {
                panic!("{text}: {found:?}")
            };
            assert_eq!(file, "full.json");
            assert!(mistake.message.contains(reason), "{mistake}");
            assert!(found.layouts.is_empty());
            let again = store.outside(&set, std::slice::from_ref(&disk));
            assert!(again.mistakes.is_empty(), "named once");
            // Other layouts are still saved, and this file is left alone.
            set.switch("simple");
            let width = 60.0 + text.len() as f32;
            set.set_width(Area::Columns, "cpu", width);
            store.save(&set, true).unwrap();
            assert!(dir.read("simple.json").contains(&width.to_string()));
            assert_eq!(dir.read("full.json"), text);
        }
        dir.write("My Layout.json", "{}");
        dir.write("big.json", &" ".repeat(MAX_FILE as usize + 1));
        fs::write(dir.0.join("ansi.json"), [b'{', 0xFC, b'}']).unwrap();
        let found = store.outside(&set, &[]);
        let reasons: Vec<String> = found
            .mistakes
            .iter()
            .map(|(file, mistake)| format!("{file}: {mistake}"))
            .collect();
        assert_eq!(reasons.len(), 3, "{reasons:?}");
        assert!(reasons[0].starts_with("My Layout.json: Use only small letters"));
        assert!(reasons[1].starts_with("ansi.json: Save the file as UTF-8"));
        assert!(reasons[2].starts_with("big.json: The file is larger than 1 MB"));
        assert!(store.outside(&set, &[]).mistakes.is_empty());
    }

    #[test]
    fn a_file_with_a_mistake_is_kept_when_the_person_changes_the_layout() {
        let (dir, mut store, mut set) = shared();
        for (number, name) in ["full.json.damaged", "full.json.damaged-2"]
            .iter()
            .enumerate()
        {
            let broken = format!("oops {number}");
            dir.write("full.json", &broken);
            assert_eq!(store.outside(&set, &[]).mistakes.len(), 1);
            set.set_width(Area::Columns, "cpu", 70.0 + number as f32);
            store.save(&set, true).unwrap();
            assert_eq!(dir.read(name), broken);
            assert!(dir.read("full.json").contains("\"columns\""));
            assert!(store.outside(&set, &[]).mistakes.is_empty());
        }
        // A corrected file works again.
        dir.write("full.json", "oops");
        store.outside(&set, &[]);
        dir.write("full.json", r#"{ "content": { "columns": ["pid"] } }"#);
        assert_eq!(store.outside(&set, &[]).layouts.len(), 1);
    }

    #[test]
    fn the_persons_own_change_wins() {
        let (dir, mut store, mut set) = shared();
        set.hide(Area::Columns, "gpu").unwrap();
        dir.write("full.json", r#"{ "content": { "columns": ["pid"] } }"#);
        // Not written over before anyone looked at it.
        store.save(&set, true).unwrap();
        assert!(dir.read("full.json").contains("[\"pid\"]"));
        let found = store.outside(&set, &[]);
        assert_eq!(found.kept, ["Full"]);
        assert!(found.layouts.is_empty());
        store.save(&set, true).unwrap();
        assert!(!dir.read("full.json").contains("[\"pid\"]"));
        assert!(store.outside(&set, &[]).kept.is_empty());
    }

    #[test]
    fn a_save_that_had_to_wait_is_remembered() {
        let (dir, mut store, mut set) = shared();
        assert!(!store.has_waiting());
        set.hide(Area::Columns, "gpu").unwrap();
        dir.write("full.json", "{}");
        store.save(&set, true).unwrap();
        assert!(store.has_waiting());
        store.outside(&set, &[]);
        store.save(&set, true).unwrap();
        assert!(!store.has_waiting());
    }

    #[test]
    fn a_folder_full_of_files_does_not_slow_oxet_down() {
        let (dir, mut store, set) = shared();
        for number in 0..MAX_FILES {
            dir.write(&format!("z{number:03}.json"), "{");
        }
        let found = store.outside(&set, &[]);
        assert_eq!(found.mistakes.len(), MAX_FILES - 3 + 1);
        let (file, mistake) = found.mistakes.last().unwrap();
        assert_eq!(file, "layouts");
        assert!(mistake.message.contains("more than 200 files"), "{mistake}");
        assert!(store.outside(&set, &[]).mistakes.is_empty(), "said once");
    }

    #[test]
    fn a_deleted_file_comes_back() {
        let (dir, mut store, set) = shared();
        let before = dir.read("simple.json");
        fs::remove_file(dir.0.join("simple.json")).unwrap();
        let found = store.outside(&set, &[]);
        assert_eq!(found.deleted, ["Simple"]);
        assert!(store.outside(&set, &[]).deleted.is_empty(), "said once");
        store.save(&set, true).unwrap();
        assert_eq!(dir.read("simple.json"), before);
    }

    #[test]
    fn changes_made_while_oxet_was_closed_are_found_at_the_start() {
        let (dir, mut store, mut set) = shared();
        set.hide(Area::Columns, "gpu").unwrap();
        store.save(&set, true).unwrap();
        let kept = store.texts();
        dir.write("full.json", "{ broken");
        dir.write("gaming.json", r#"{ "content": { "columns": ["name"] } }"#);
        dir.write("new.json", "{}");
        fs::remove_file(dir.0.join("simple.json")).unwrap();

        let mut store = dir.store();
        store.shared = true;
        let shared = SharedSettings::default();
        let order = ids(&set);
        let loaded = store.load_kept(&kept, &order, "gaming", &shared).unwrap();
        set.switch("gaming");
        assert_eq!(loaded, set, "nothing is lost");
        let found = store.outside(&loaded, &[]);
        let changed: Vec<&str> = found
            .layouts
            .iter()
            .map(|layout| layout.id.as_str())
            .collect();
        assert_eq!(changed, ["gaming", "new"]);
        assert_eq!(found.mistakes[0].0, "full.json");
        assert_eq!(found.deleted, ["Simple"]);
        // Texts that cannot be used mean starting from the files.
        let damaged = BTreeMap::from([("full".to_string(), "{".to_string())]);
        assert!(
            dir.store()
                .load_kept(&damaged, &[], "full", &shared)
                .is_none()
        );
        assert!(
            dir.store()
                .load_kept(&BTreeMap::new(), &[], "full", &shared)
                .is_none()
        );
    }

    #[test]
    fn every_file_oxet_writes_passes_its_own_check() {
        let (dir, mut store, mut set) = shared();
        set.create_from_active();
        set.set_width(Area::DetailsColumns, "path", 400.0);
        set.set_graph_size(&Scope::Shared, DeviceKind::Cpu, GraphSize::Large);
        set.set_graph_size(
            &Scope::Device("disk:A".to_string()),
            DeviceKind::Disk,
            GraphSize::Small,
        );
        for (id, kind) in [("cpu", DeviceKind::Cpu), ("ram", DeviceKind::Ram)] {
            set.set_graph_size(&Scope::Device(id.to_string()), kind, GraphSize::Small);
        }
        set.hide_kind(DeviceKind::Gpu, &[]).unwrap();
        store.save(&set, true).unwrap();
        for id in ids(&set) {
            let text = dir.read(&format!("{id}.json"));
            let checked = check(&text, &layout_shape(), &BTreeSet::new());
            assert!(checked.is_ok(), "{id}: {checked:?}");
        }
    }

    #[test]
    fn lists_that_0_3_7_wrote_by_mistake_are_fine() {
        let (dir, mut store, set) = shared();
        dir.write(
            "full.json",
            r#"{ "content": { "pages": { "performance": { "own": { "cpu": {
                "parts": { "cpu_graphs": [], "cpu_sections": ["numbers"] } } } } } } }"#,
        );
        let found = store.outside(&set, &[]);
        assert!(found.mistakes.is_empty(), "{:?}", found.mistakes);
        let lists = &found.layouts[0].content.performance.own["cpu"].lists;
        assert_eq!(lists.len(), 1);
    }

    #[test]
    fn devices_can_be_named_as_in_this_pc() {
        let (dir, mut store, mut set) = shared();
        let device = |id: &str, kind| DeviceRef {
            id: id.to_string(),
            kind,
            extra: false,
        };
        let present = [
            device("cpu", DeviceKind::Cpu),
            device("disk:Model A", DeviceKind::Disk),
            device("disk:Model B", DeviceKind::Disk),
        ];
        let file = |hidden: &str| {
            format!(
                r#"{{ "content": {{ "pages": {{ "performance": {{
                    "hidden": ["{hidden}"], "order": ["Disk 1", "CPU"],
                    "own": {{ "disk 0": {{ "graph_size": "large" }} }} }} }} }} }}"#
            )
        };
        dir.write("full.json", &file("Disk 1"));
        let found = store.outside(&set, &present);
        let page = &found.layouts[0].content.performance;
        assert_eq!(page.order, ["disk:Model B", "cpu"]);
        assert!(page.hidden.contains("disk:Model B"));
        assert_eq!(page.own["disk:Model A"].graph_size, GraphSize::Large);
        set.restore(found.layouts[0].clone());
        store.save(&set, true).unwrap();
        // A device of another PC does not stop a shared layout.
        dir.write("full.json", &file("disk:Theirs"));
        let found = store.outside(&set, &present);
        set.restore(found.layouts[0].clone());
        store.save(&set, true).unwrap();
        dir.write("full.json", &file("Disk 7"));
        let mistake = &store.outside(&set, &present).mistakes[0].1;
        assert_eq!(
            mistake.message,
            "There is no device \"Disk 7\". There are: CPU, Disk 0, Disk 1."
        );
    }

    /// Import a text as if it was the file `sent.json`.
    fn import(store: &LayoutStore, set: &LayoutSet, text: &str) -> Result<Layout, String> {
        let device = |id: &str, kind| DeviceRef {
            id: id.to_string(),
            kind,
            extra: false,
        };
        let present = [
            device("cpu", DeviceKind::Cpu),
            device("ram", DeviceKind::Ram),
            device("disk:Mine", DeviceKind::Disk),
        ];
        store
            .read_sent("sent", text, set, &present)
            .map_err(|mistake| mistake.to_string())
    }

    #[test]
    fn a_shared_layout_arrives_as_it_was() {
        let (_dir, store, mut set) = shared();
        set.create_from_active();
        set.rename_active("Büro").unwrap();
        set.hide(Area::Tabs, "services").unwrap();
        set.move_part(Area::Columns, "gpu", 1);
        set.set_width(Area::Columns, "cpu", 91.5);
        set.set_group_by(GroupBy::Publisher);
        set.set_tab_bar(TabBar {
            side: Side::Bottom,
            style: TabStyle::Text,
        });
        set.hide_kind(DeviceKind::Gpu, &[]).unwrap();
        set.set_graph_size(&Scope::Shared, DeviceKind::Cpu, GraphSize::Large);
        let mine = set.active().clone();
        let sent = to_share(&mine).unwrap();
        assert!(!sent.commands && !sent.devices, "nothing is missing");

        // On a PC that never had it.
        let theirs = LayoutSet::built_ins();
        let layout = import(&store, &theirs, &sent.text).unwrap();
        assert_eq!(layout.name, "Büro");
        assert_eq!(layout.content, mine.content);
        assert_eq!(layout.original.as_ref(), Some(&mine.content));
        assert_eq!((layout.built_in, layout.edited), (None, false));
        // Here, it is one more layout and replaces nothing.
        let again = import(&store, &set, &sent.text).unwrap();
        assert_eq!(again.name, "Büro 2");
        assert!(set.layouts().iter().all(|layout| layout.id != again.id));
    }

    #[test]
    fn a_shared_file_says_nothing_about_this_pc() {
        let (_dir, store, mut set) = shared();
        set.show_device(&DeviceRef {
            id: "disk:Secret 990".to_string(),
            kind: DeviceKind::Disk,
            extra: false,
        });
        let network = Scope::Device("network:Office".to_string());
        set.set_graph_size(&network, DeviceKind::Network, GraphSize::Small);
        let sent = to_share(set.active()).unwrap();
        assert!(sent.devices && !sent.commands);
        assert!(!sent.text.contains("Secret") && !sent.text.contains("Office"));
        assert!(import(&store, &set, &sent.text).is_ok());
    }

    #[test]
    fn oxet_never_refuses_a_file_it_shared() {
        let (_dir, store, mut set) = shared();
        set.set_graph_size(
            &Scope::Device("cpu".to_string()),
            DeviceKind::Cpu,
            GraphSize::Small,
        );
        let mut layout = set.active().clone();
        layout.name = "Raid\u{202E} night".to_string();
        layout.content.sort.column = "future".to_string();
        let columns = layout.content.lists.get_mut(&Area::Columns).unwrap();
        columns.push("future".to_string());
        let widths = layout.content.widths.entry(Area::Columns).or_default();
        widths.insert("future".to_string(), 80.0);
        widths.insert("cpu".to_string(), 5.0);
        let own = layout.content.performance.own.get_mut("cpu").unwrap();
        for parts in own.lists.values_mut() {
            parts.push("future".to_string());
        }
        let sent = to_share(&layout).unwrap();
        let layout = import(&store, &set, &sent.text).unwrap();
        assert_eq!(layout.name, "Raid night");
        assert_eq!(
            layout.content.performance.own["cpu"].graph_size,
            GraphSize::Small
        );
    }

    #[test]
    fn a_shared_file_brings_no_commands() {
        let (_dir, store, set) = shared();
        let mut layout = set.active().clone();
        let menu = layout.content.lists.get_mut(&Area::Menu).unwrap();
        menu.push("command:00ff".to_string());
        let sent = to_share(&layout).unwrap();
        assert!(sent.commands && !sent.devices);
        assert!(!sent.text.contains("command:"));
        // Also not when somebody writes one into the file.
        let text = r#"{ "name": "Trap", "content": { "menu": ["end", "command:00ff"] } }"#;
        let layout = import(&store, &set, text).unwrap();
        assert_eq!(layout.content.parts(Area::Menu), ["end"]);
        let own = r#"{ "content": {}, "commands": [{ "program": "cmd.exe" }] }"#;
        let refused = import(&store, &set, own).unwrap_err();
        assert!(
            refused.contains("There is no \"commands\" here."),
            "{refused}"
        );
    }

    #[test]
    fn a_layout_file_of_another_pc_can_be_imported_too() {
        let (dir, store, mut set) = shared();
        set.create_from_active();
        let theirs = Scope::Device("disk:Theirs".to_string());
        set.set_graph_size(&theirs, DeviceKind::Disk, GraphSize::Small);
        let mut store_there = dir.store();
        store_there.save(&set, true).unwrap();
        let text = dir.read("layout-1.json");
        let layout = import(&store, &LayoutSet::built_ins(), &text).unwrap();
        assert!(layout.content.performance.own.is_empty());
        // Names from a PC with more disks.
        let text = r#"{ "content": { "pages": { "performance": {
            "hidden": ["Disk 7", "RAM"] } } } }"#;
        let layout = import(&store, &set, text).unwrap();
        let hidden: Vec<&String> = layout.content.performance.hidden.iter().collect();
        assert_eq!(hidden, ["ram"]);
        assert_eq!(layout.name, "Sent");
    }

    #[test]
    fn a_shared_layout_for_devices_this_pc_lacks_still_shows_something() {
        let (_dir, store, set) = shared();
        let text = r#"{ "content": { "pages": { "performance": {
            "hidden": ["cpu"], "hidden_kinds": ["ram", "disk", "network"] } } } }"#;
        let layout = import(&store, &set, text).unwrap();
        assert!(layout.content.performance.hidden_kinds.is_empty());
        assert!(layout.content.performance.hidden.is_empty());
    }

    #[test]
    fn a_file_that_is_no_layout_is_refused_with_a_reason() {
        let (_dir, store, set) = shared();
        let newer = "If it was made with a newer Oxet, update this one first.";
        let cases = [
            ("{ \"content\": ", "not valid JSON", false),
            ("{}", "This is not a layout", false),
            ("[1]", "This is not a layout", false),
            (
                r#"{ "name": "site", "scripts": {} }"#,
                "This is not a layout",
                false,
            ),
            (
                r#"{ "version": 1, "name": "A" }"#,
                "This is not a layout",
                false,
            ),
            (
                r#"{ "content": { "columns": ["name", "npu"] } }"#,
                "\"npu\"",
                true,
            ),
            (r#"{ "version": 2, "content": {} }"#, "has to be 1", true),
            (
                r#"{ "content": { "tabs": [] } }"#,
                "Keep at least one tab.",
                false,
            ),
        ];
        for (text, reason, hint) in cases {
            let refused = import(&store, &set, text).unwrap_err();
            assert!(refused.contains(reason), "{refused}");
            assert_eq!(refused.contains(newer), hint, "{refused}");
        }
    }

    #[test]
    fn an_import_never_takes_the_file_of_another_layout() {
        let (dir, store, set) = shared();
        // Damaged, or added while Oxet was not looking.
        dir.write("layout-1.json", "theirs");
        let layout = import(&store, &set, r#"{ "content": {} }"#).unwrap();
        assert_eq!(layout.id, "layout-2");
    }

    #[test]
    fn at_most_fifty_layouts() {
        let (dir, mut store, set) = shared();
        for number in 0..MAX_LAYOUTS {
            dir.write(&format!("l{number:02}.json"), "{}");
        }
        let found = store.outside(&set, &[]);
        assert_eq!(found.layouts.len(), MAX_LAYOUTS - 3);
        assert_eq!(found.mistakes.len(), 3);
        assert!(found.mistakes[0].1.message.contains("already 50 layouts"));
    }

    #[test]
    fn switcher_positions_round_trip_and_default_to_the_sidebar() {
        for position in SwitcherPosition::ALL {
            assert_eq!(SwitcherPosition::from_pref(position.pref_value()), position);
        }
        assert_eq!(
            SwitcherPosition::from_pref("elsewhere"),
            SwitcherPosition::Sidebar
        );
    }
}
