//! Saves each layout as its own JSON file.
//!
//! A file Oxet cannot read is never written to or deleted, and a save goes to
//! a temporary file first so an interruption cannot damage the last version.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tm_core::{BuiltIn, CATALOG_REVISION, Layout, LayoutContent, LayoutSet, SavedSort, catalog};

const FILE_VERSION: u32 = 1;
const MAX_NAME_CHARS: usize = 30;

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
                set.set_width(column, width);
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

#[derive(Serialize, Deserialize)]
struct LayoutFile {
    version: u32,
    id: String,
    name: String,
    built_in: Option<String>,
    edited: bool,
    revision: u32,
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
}

impl From<&LayoutContent> for ContentFile {
    fn from(content: &LayoutContent) -> Self {
        Self {
            tabs: content.tabs.clone(),
            columns: content.columns.clone(),
            toolbar: content.toolbar.clone(),
            menu: content.menu.clone(),
            widths: content.widths.clone(),
            name_auto_grow: content.name_auto_grow,
            sort_column: content.sort.column.clone(),
            sort_descending: content.sort.descending,
        }
    }
}

impl From<ContentFile> for LayoutContent {
    fn from(file: ContentFile) -> Self {
        Self {
            tabs: file.tabs,
            columns: file.columns,
            toolbar: file.toolbar,
            menu: file.menu,
            widths: file.widths,
            name_auto_grow: file.name_auto_grow,
            sort: SavedSort {
                column: file.sort_column,
                descending: file.sort_descending,
            },
        }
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
            content: (&layout.content).into(),
            original: layout.original.as_ref().map(Into::into),
        }
    }
}

impl From<LayoutFile> for Layout {
    fn from(file: LayoutFile) -> Self {
        let name: String = file.name.trim().chars().take(MAX_NAME_CHARS).collect();
        Self {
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
            content: file.content.into(),
            original: file.original.map(Into::into),
        }
    }
}

/// Layouts read at startup.
pub struct Loaded {
    pub set: LayoutSet,
    /// Names of files that could not be read. They are left untouched.
    pub damaged: Vec<String>,
}

pub struct LayoutStore {
    dir: PathBuf,
    /// Files this store has read or written, so nothing else is ever deleted.
    known: BTreeSet<String>,
    /// Last text written per layout, to skip saves that change nothing.
    written: HashMap<String, String>,
}

impl LayoutStore {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            known: BTreeSet::new(),
            written: HashMap::new(),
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
    pub fn load(&mut self, order: &[String], active: &str, legacy: &LegacyTable) -> Loaded {
        let files = layout_files(&self.dir);
        if files.is_empty() {
            let mut set = LayoutSet::built_ins();
            legacy.apply_to(&mut set);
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
            match self.read(&stem) {
                Some(layout) => {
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
        layouts.sort_by_key(|layout| {
            let position = order.iter().position(|id| *id == layout.id);
            (position.unwrap_or(usize::MAX), layout.name.to_lowercase())
        });
        let mut set = LayoutSet::from_parts(layouts, active, reserved.clone())
            .unwrap_or_else(|| LayoutSet::built_ins_reserving(reserved));
        set.apply_update(catalog(), CATALOG_REVISION);
        Loaded { set, damaged }
    }

    fn read(&self, stem: &str) -> Option<Layout> {
        if !is_valid_id(stem) {
            return None;
        }
        let text = fs::read_to_string(self.path(stem)).ok()?;
        let file: LayoutFile = serde_json::from_str(&text).ok()?;
        (file.version == FILE_VERSION && file.id == stem).then(|| file.into())
    }

    /// Write changed layouts. With `prune`, also delete the files of layouts
    /// that no longer exist.
    pub fn save(&mut self, set: &LayoutSet, prune: bool) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        for layout in set.layouts() {
            if !is_valid_id(&layout.id) || set.reserved_ids().contains(&layout.id) {
                continue;
            }
            let text = serde_json::to_string_pretty(&LayoutFile::from(layout))?;
            if self.written.get(&layout.id) == Some(&text) && self.path(&layout.id).is_file() {
                continue;
            }
            write_safely(&self.path(&layout.id), &text)?;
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
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                    _ => {
                        self.known.remove(&id);
                        self.written.remove(&id);
                    }
                }
            }
        }
        Ok(())
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }
}

/// Replace a file so that an interruption leaves the previous version whole.
pub(crate) fn write_safely(path: &Path, text: &str) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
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
    use tm_core::{Area, SavedSort};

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
        let mut set = dir.store().load(&[], "full", &LegacyTable::default()).set;
        set.hide(Area::Columns, "gpu").unwrap();
        set.move_part(Area::Columns, "cpu", 0);
        set.set_width("cpu", 91.5);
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

        let loaded = dir
            .store()
            .load(&ids(&set), "layout-1", &LegacyTable::default());
        assert!(loaded.damaged.is_empty());
        assert_eq!(ids(&loaded.set), ["layout-1", "full", "simple", "gaming"]);
        assert_eq!(loaded.set.active(), set.active());
        assert_eq!(loaded.set.layouts()[1], set.layouts()[1]);
        assert_eq!(
            loaded.set.layouts()[2].content.columns,
            ["name", "cpu", "ram", "future"]
        );
        dir.store().save(&loaded.set, true).unwrap();
        assert!(dir.read("simple.json").contains("future"));
    }

    #[test]
    fn first_start_carries_old_widths_and_sort_into_full() {
        let dir = TempDir::new();
        let mut legacy = LegacyTable::default();
        legacy.widths[4] = 140.0;
        legacy.name_auto_grow = false;
        legacy.sort_column = 4;
        legacy.sort_descending = false;
        let set = dir.store().load(&[], "full", &legacy).set;
        let full = &set.active().content;
        assert_eq!(full.widths.len(), 1);
        assert_eq!(full.widths.get("ram"), Some(&140.0));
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
        let loaded = store.load(&["full".to_string()], "full", &LegacyTable::default());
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
        let loaded = dir.store().load(&[], "gaming", &LegacyTable::default());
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
        let loaded = store.load(&[], "full", &LegacyTable::default());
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
        let mut set = store.load(&[], "full", &LegacyTable::default()).set;
        store.save(&set, true).unwrap();
        set.switch("simple");
        set.delete_active().unwrap();
        store.save(&set, false).unwrap();
        assert!(dir.0.join("simple.json").is_file());
        store.save(&set, true).unwrap();
        assert!(!dir.0.join("simple.json").exists());
        let again = dir.store().load(&[], "full", &LegacyTable::default()).set;
        assert_eq!(ids(&again), ["full", "gaming"]);
    }

    #[test]
    fn files_added_while_running_are_not_deleted() {
        let dir = TempDir::new();
        let mut store = dir.store();
        let set = store.load(&[], "full", &LegacyTable::default()).set;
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
    fn a_leftover_temp_file_is_ignored() {
        let dir = TempDir::new();
        dir.store().save(&LayoutSet::built_ins(), true).unwrap();
        dir.write("full.json.tmp", "{half");
        let loaded = dir.store().load(&[], "full", &LegacyTable::default());
        assert!(loaded.damaged.is_empty());
        assert_eq!(loaded.set.layouts().len(), 3);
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
