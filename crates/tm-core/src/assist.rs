//! What a connected AI tool may change: layouts, and nothing else.
//!
//! A request works on a copy with the same functions Customize mode uses, so
//! the same rules hold. It is applied as a whole or not at all. There is no
//! edit for deleting a layout, ending a process, controlling a service,
//! running a command or changing other settings, so none can be asked for.

use std::collections::BTreeMap;
use std::fmt;

use crate::devices::{DeviceRef, GraphSize, ListSide, Scope};
use crate::layout::{Layout, LayoutError, LayoutSet, SavedSort, Side, TabStyle};
use crate::parts::{Area, DeviceKind, part};

pub const MAX_LAYOUTS: usize = 50;
pub const MAX_EDITS: usize = 200;
const WIDTHS: std::ops::RangeInclusive<f32> = 30.0..=1400.0;

/// One change to a layout. Devices are named by their alias.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Hide {
        area: Area,
        part: String,
        device: Option<String>,
    },
    /// At a position among the shown parts, or at the end.
    Show {
        area: Area,
        part: String,
        at: Option<usize>,
        device: Option<String>,
    },
    Move {
        area: Area,
        part: String,
        to: usize,
        device: Option<String>,
    },
    Width {
        area: Area,
        column: String,
        width: f32,
    },
    Sort {
        area: Area,
        column: String,
        descending: bool,
    },
    Tabs {
        side: Option<Side>,
        style: Option<TabStyle>,
    },
    DeviceList(ListSide),
    GraphSize {
        kind: DeviceKind,
        size: GraphSize,
        device: Option<String>,
    },
    HideDevice(String),
    ShowDevice(String),
    MoveDevice {
        device: String,
        to: usize,
    },
    HideKind(DeviceKind),
    ShowKind(DeviceKind),
    ViewAll(bool),
    AllAdapters(bool),
    /// Let a device follow the others of its kind again.
    UseSharedSetup(String),
}

/// Names a tool sees for the devices of this PC, such as "Disk 0". The real
/// ones say a lot about a PC, so they are only added when the person shares
/// them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeviceNames {
    devices: Vec<NamedDevice>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamedDevice {
    pub alias: String,
    pub device: DeviceRef,
    pub title: Option<String>,
}

impl DeviceNames {
    /// `titles` are the real names by device ID, if the person shares them.
    pub fn new(present: &[DeviceRef], titles: Option<&BTreeMap<String, String>>) -> Self {
        let mut counts: BTreeMap<DeviceKind, usize> = BTreeMap::new();
        let devices = present
            .iter()
            .map(|device| {
                let count = counts.entry(device.kind).or_insert(0);
                let alias = match device.kind {
                    DeviceKind::Cpu => "CPU".to_string(),
                    DeviceKind::Ram => "RAM".to_string(),
                    DeviceKind::Disk => format!("Disk {count}"),
                    DeviceKind::Network => format!("Network {count}"),
                    DeviceKind::Gpu => format!("GPU {count}"),
                };
                *count += 1;
                NamedDevice {
                    alias,
                    device: device.clone(),
                    title: titles.and_then(|titles| titles.get(&device.id).cloned()),
                }
            })
            .collect();
        Self { devices }
    }

    pub fn all(&self) -> &[NamedDevice] {
        &self.devices
    }

    pub fn present(&self) -> Vec<DeviceRef> {
        self.devices
            .iter()
            .map(|named| named.device.clone())
            .collect()
    }

    pub fn alias(&self, id: &str) -> Option<&str> {
        self.devices
            .iter()
            .find(|named| named.device.id == id)
            .map(|named| named.alias.as_str())
    }

    fn find(&self, alias: &str) -> Result<&DeviceRef, Reason> {
        self.devices
            .iter()
            .find(|named| named.alias.eq_ignore_ascii_case(alias.trim()))
            .map(|named| &named.device)
            .ok_or_else(|| {
                let known: Vec<&str> = self
                    .devices
                    .iter()
                    .map(|named| named.alias.as_str())
                    .collect();
                Reason(format!(
                    "There is no device \"{}\". There are: {}.",
                    short(alias),
                    known.join(", ")
                ))
            })
    }
}

/// Text from a request, safe to repeat in an answer.
fn short(text: &str) -> String {
    crate::model::one_line(text)
        .trim()
        .chars()
        .take(60)
        .collect()
}

/// Why an edit is not possible.
struct Reason(String);

impl From<LayoutError> for Reason {
    fn from(error: LayoutError) -> Self {
        Self(error.to_string())
    }
}

/// Why a request changed nothing, in words a tool can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssistError {
    UnknownLayout {
        asked: String,
        known: Vec<String>,
    },
    Name(String),
    TooManyLayouts,
    TooManyEdits,
    /// The position counts from 1.
    Edit {
        number: usize,
        reason: String,
    },
}

impl fmt::Display for AssistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownLayout { asked, known } => write!(
                f,
                "There is no layout \"{asked}\". There are: {}.",
                known.join(", ")
            ),
            Self::Name(reason) => f.write_str(reason),
            Self::TooManyLayouts => write!(
                f,
                "There are already {MAX_LAYOUTS} layouts. Change one of them instead."
            ),
            Self::TooManyEdits => write!(f, "Use {MAX_EDITS} edits or fewer in one request."),
            Self::Edit { number, reason } => write!(
                f,
                "Nothing was changed, because edit {number} is not possible: {reason}"
            ),
        }
    }
}

impl std::error::Error for AssistError {}

/// A request that worked.
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    pub set: LayoutSet,
    /// Name of the layout it was about.
    pub layout: String,
    /// Parts Oxet does not have, which were skipped.
    pub ignored: Vec<String>,
}

/// A layout by the name a tool knows it by, or the open one.
fn find<'a>(set: &'a LayoutSet, asked: Option<&str>) -> Result<&'a Layout, AssistError> {
    let Some(asked) = asked else {
        return Ok(set.active());
    };
    let name = asked.trim().to_lowercase();
    set.layouts()
        .iter()
        .find(|layout| layout.name.to_lowercase() == name)
        .ok_or_else(|| AssistError::UnknownLayout {
            asked: short(asked),
            known: set
                .layouts()
                .iter()
                .map(|layout| layout.name.clone())
                .collect(),
        })
}

/// Change a layout without switching to it.
pub fn change_layout(
    set: &LayoutSet,
    layout: Option<&str>,
    edits: &[Edit],
    devices: &DeviceNames,
) -> Result<Changed, AssistError> {
    let target = find(set, layout)?;
    let (id, name) = (target.id.clone(), target.name.clone());
    let mut changed = set.clone();
    let open = changed.active().id.clone();
    changed.switch(&id);
    let ignored = apply(&mut changed, edits, devices)?;
    changed.switch(&open);
    Ok(Changed {
        set: changed,
        layout: name,
        ignored,
    })
}

/// Make a layout from another one, or from the open one. It is not opened.
pub fn create_layout(
    set: &LayoutSet,
    name: &str,
    copy_of: Option<&str>,
    edits: &[Edit],
    devices: &DeviceNames,
) -> Result<Changed, AssistError> {
    if set.layouts().len() >= MAX_LAYOUTS {
        return Err(AssistError::TooManyLayouts);
    }
    let source = find(set, copy_of)?.id.clone();
    let mut changed = set.clone();
    let open = changed.active().id.clone();
    changed.switch(&source);
    changed.create_from_active();
    rename(&mut changed, name)?;
    let ignored = apply(&mut changed, edits, devices)?;
    let layout = changed.active().name.clone();
    changed.switch(&open);
    Ok(Changed {
        set: changed,
        layout,
        ignored,
    })
}

pub fn rename_layout(set: &LayoutSet, layout: &str, name: &str) -> Result<Changed, AssistError> {
    let id = find(set, Some(layout))?.id.clone();
    let mut changed = set.clone();
    let open = changed.active().id.clone();
    changed.switch(&id);
    rename(&mut changed, name)?;
    let layout = changed.active().name.clone();
    changed.switch(&open);
    Ok(Changed {
        set: changed,
        layout,
        ignored: Vec::new(),
    })
}

pub fn switch_layout(set: &LayoutSet, layout: &str) -> Result<Changed, AssistError> {
    let target = find(set, Some(layout))?;
    let (id, layout) = (target.id.clone(), target.name.clone());
    let mut changed = set.clone();
    changed.switch(&id);
    Ok(Changed {
        set: changed,
        layout,
        ignored: Vec::new(),
    })
}

/// What a request did, as little as is needed to take it back.
#[derive(Debug, Clone, PartialEq)]
pub struct Touched {
    /// Each layout before and after, `None` where it did not exist.
    layouts: Vec<(Option<Layout>, Layout)>,
    open_before: String,
    open_after: String,
}

impl Touched {
    pub fn between(before: &LayoutSet, after: &LayoutSet) -> Self {
        let layouts = after
            .layouts()
            .iter()
            .filter_map(|layout| {
                let old = by_id(before, &layout.id);
                (old.as_ref() != Some(layout)).then(|| (old, layout.clone()))
            })
            .collect();
        Self {
            layouts,
            open_before: before.active().id.clone(),
            open_after: after.active().id.clone(),
        }
    }

    /// Take the request back, only if what it touched is still as it left it.
    /// `None` when someone changed that since.
    pub fn take_back(&self, current: &LayoutSet) -> Option<LayoutSet> {
        let mut result = current.clone();
        for (old, changed) in &self.layouts {
            if by_id(current, &changed.id).as_ref() != Some(changed) {
                return None;
            }
            match old {
                Some(old) => {
                    result.restore(old.clone());
                    if by_id(&result, &changed.id)?.name != old.name {
                        return None; // Someone gave that name to another layout.
                    }
                }
                None => {
                    let open = result.active().id.clone();
                    result.switch(&changed.id);
                    result.delete_active().ok()?;
                    let next = if open == changed.id {
                        &self.open_before
                    } else {
                        &open
                    };
                    result.switch(next);
                }
            }
        }
        // Someone may have opened another layout by now, which stays open.
        if self.open_before != self.open_after && current.active().id == self.open_after {
            result.switch(&self.open_before);
        }
        Some(result)
    }
}

fn by_id(set: &LayoutSet, id: &str) -> Option<Layout> {
    set.layouts().iter().find(|layout| layout.id == id).cloned()
}

fn rename(set: &mut LayoutSet, name: &str) -> Result<(), AssistError> {
    if name.chars().any(char::is_control) {
        return Err(AssistError::Name("Use a name on one line.".to_string()));
    }
    set.rename_active(crate::model::one_line(name).as_ref())
        .map_err(|error| AssistError::Name(error.to_string()))
}

/// Edit the active layout. Returns the parts that were skipped.
fn apply(
    set: &mut LayoutSet,
    edits: &[Edit],
    devices: &DeviceNames,
) -> Result<Vec<String>, AssistError> {
    if edits.len() > MAX_EDITS {
        return Err(AssistError::TooManyEdits);
    }
    let mut ignored = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        if let Some((area, id)) = named_part(edit)
            && part(area, id).is_none()
        {
            ignored.push(format!("{} in {}", short(id), area.key()));
            continue;
        }
        apply_one(set, edit, devices).map_err(|Reason(reason)| AssistError::Edit {
            number: index + 1,
            reason,
        })?;
    }
    Ok(ignored)
}

fn named_part(edit: &Edit) -> Option<(Area, &str)> {
    match edit {
        Edit::Hide { area, part, .. }
        | Edit::Show { area, part, .. }
        | Edit::Move { area, part, .. } => Some((*area, part)),
        Edit::Width { area, column, .. } | Edit::Sort { area, column, .. } => Some((*area, column)),
        _ => None,
    }
}

/// The device a part edit is about, which has to be of the area's kind.
fn scope(
    area_kind: Option<DeviceKind>,
    device: Option<&String>,
    devices: &DeviceNames,
) -> Result<Scope, Reason> {
    let Some(alias) = device else {
        return Ok(Scope::Shared);
    };
    let device = devices.find(alias)?;
    if area_kind != Some(device.kind) {
        return Err(Reason(format!(
            "{} has no such part. Leave out the device, or use an area of its kind.",
            short(alias)
        )));
    }
    Ok(Scope::Device(device.id.clone()))
}

fn apply_one(set: &mut LayoutSet, edit: &Edit, devices: &DeviceNames) -> Result<(), Reason> {
    match edit {
        Edit::Hide { area, part, device } => {
            let scope = scope(area.device_kind(), device.as_ref(), devices)?;
            set.hide_in(&scope, *area, part)?;
        }
        Edit::Show {
            area,
            part,
            at,
            device,
        } => {
            let scope = scope(area.device_kind(), device.as_ref(), devices)?;
            set.show_in(&scope, *area, part);
            if let Some(at) = at {
                set.move_part_in(&scope, *area, part, *at);
            }
        }
        Edit::Move {
            area,
            part,
            to,
            device,
        } => {
            let scope = scope(area.device_kind(), device.as_ref(), devices)?;
            if !set.active().content.shows_for(*area, part, &scope) {
                return Err(Reason(format!("{part} is hidden. Show it first.")));
            }
            set.move_part_in(&scope, *area, part, *to);
        }
        Edit::Width {
            area,
            column,
            width,
        } => {
            let table = matches!(
                area,
                Area::Columns | Area::DetailsColumns | Area::ServicesColumns
            );
            if !table {
                return Err(Reason("Only columns have a width.".to_string()));
            }
            if !WIDTHS.contains(width) {
                return Err(Reason(format!(
                    "Use a width from {} to {}.",
                    WIDTHS.start(),
                    WIDTHS.end()
                )));
            }
            if *area == Area::Columns && column == "name" {
                set.set_name_auto_grow(false);
            }
            set.set_width(*area, column, *width);
        }
        Edit::Sort {
            area,
            column,
            descending,
        } => {
            if !set.active().content.shows(*area, column) {
                return Err(Reason(format!("{column} is hidden. Show it first.")));
            }
            let sort = SavedSort {
                column: column.clone(),
                descending: *descending,
            };
            match area {
                Area::Columns => set.set_sort(sort),
                Area::DetailsColumns => set.set_details_sort(sort),
                _ => {
                    return Err(Reason(
                        "Only Processes and Details can be sorted.".to_string(),
                    ));
                }
            }
        }
        Edit::Tabs { side, style } => {
            let mut bar = set.active().content.tab_bar;
            bar.side = side.unwrap_or(bar.side);
            bar.style = style.unwrap_or(bar.style);
            set.set_tab_bar(bar);
        }
        Edit::DeviceList(side) => set.set_performance(|page| page.list_side = *side),
        Edit::GraphSize { kind, size, device } => {
            let scope = scope(Some(*kind), device.as_ref(), devices)?;
            set.set_graph_size(&scope, *kind, *size);
        }
        Edit::HideDevice(alias) => {
            let id = devices.find(alias)?.id.clone();
            set.hide_device(&id, &devices.present())?;
        }
        Edit::ShowDevice(alias) => {
            let device = devices.find(alias)?.clone();
            set.show_device(&device);
        }
        Edit::MoveDevice { device, to } => {
            let id = devices.find(device)?.id.clone();
            set.move_device(&id, *to, &devices.present());
        }
        Edit::HideKind(kind) => set.hide_kind(*kind, &devices.present())?,
        Edit::ShowKind(kind) => set.show_kind(*kind),
        Edit::ViewAll(on) => set.set_performance(|page| page.view_all = *on),
        Edit::AllAdapters(on) => set.set_performance(|page| page.show_all_adapters = *on),
        Edit::UseSharedSetup(alias) => {
            let id = devices.find(alias)?.id.clone();
            set.use_shared_setup(&id);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::LayoutContent;
    use crate::parts::{BuiltIn, catalog};

    fn present() -> Vec<DeviceRef> {
        [
            ("cpu", DeviceKind::Cpu),
            ("ram", DeviceKind::Ram),
            ("disk:Secret SSD 990", DeviceKind::Disk),
            ("disk:Secret HDD", DeviceKind::Disk),
            ("network:home-lan", DeviceKind::Network),
            ("gpu:Secret GPU", DeviceKind::Gpu),
        ]
        .map(|(id, kind)| DeviceRef {
            id: id.to_string(),
            kind,
            extra: false,
        })
        .to_vec()
    }

    fn devices() -> DeviceNames {
        DeviceNames::new(&present(), None)
    }

    fn hide(area: Area, part: &str) -> Edit {
        Edit::Hide {
            area,
            part: part.to_string(),
            device: None,
        }
    }

    fn show(area: Area, part: &str, at: Option<usize>) -> Edit {
        Edit::Show {
            area,
            part: part.to_string(),
            at,
            device: None,
        }
    }

    fn change(set: &LayoutSet, edits: &[Edit]) -> Result<Changed, AssistError> {
        change_layout(set, None, edits, &devices())
    }

    fn only_tab(set: &mut LayoutSet) {
        for tab in ["performance", "details", "services"] {
            set.hide(Area::Tabs, tab).unwrap();
        }
    }

    #[test]
    fn one_impossible_edit_changes_nothing() {
        let mut set = LayoutSet::built_ins();
        only_tab(&mut set);
        let before = set.clone();
        let edits = [
            hide(Area::Columns, "gpu"),
            show(Area::Columns, "command_line", Some(0)),
            hide(Area::Tabs, "processes"),
            hide(Area::Columns, "disk"),
            Edit::ViewAll(true),
        ];
        let error = change(&set, &edits).unwrap_err();
        assert!(matches!(&error, AssistError::Edit { number: 3, .. }));
        assert!(error.to_string().contains("edit 3"));
        assert!(error.to_string().contains("Keep at least one tab."));
        assert_eq!(set, before);
        // Without it, everything else is applied.
        let edits = [&edits[..2], &edits[3..]].concat();
        let content = change(&set, &edits).unwrap().set.active().content.clone();
        assert_eq!(content.visible(Area::Columns)[0].id, "command_line");
        assert!(!content.shows(Area::Columns, "gpu"));
        assert!(content.performance.view_all);
    }

    #[test]
    fn unknown_parts_are_ignored_and_listed() {
        let set = LayoutSet::built_ins();
        let edits = [
            hide(Area::Columns, "temperature"),
            hide(Area::Columns, "gpu"),
            // A part of another area.
            show(Area::Toolbar, "command_line", None),
        ];
        let changed = change(&set, &edits).unwrap();
        assert_eq!(
            changed.ignored,
            ["temperature in columns", "command_line in toolbar"]
        );
        assert!(!changed.set.active().content.shows(Area::Columns, "gpu"));
    }

    #[test]
    fn another_layout_can_change_without_switching() {
        let set = LayoutSet::built_ins();
        for asked in ["gaming", "GAMING", " Gaming "] {
            let edits = [hide(Area::Columns, "gpu")];
            let changed = change_layout(&set, Some(asked), &edits, &devices()).unwrap();
            assert_eq!(changed.layout, "Gaming");
            assert_eq!(changed.set.active().id, "full");
            let gaming = &changed.set.layouts()[2];
            assert!(gaming.edited && !gaming.content.shows(Area::Columns, "gpu"));
            assert_eq!(changed.set.layouts()[..2], set.layouts()[..2]);
        }
    }

    #[test]
    fn a_layout_is_found_by_the_name_a_tool_can_see() {
        let mut set = LayoutSet::built_ins();
        set.switch("simple");
        set.rename_active("Tiny").unwrap();
        set.create_from_active();
        set.rename_active("Simple").unwrap();
        set.create_from_active();
        set.rename_active("layout-1").unwrap();
        for name in ["Simple", "Tiny", "layout-1"] {
            let edits = [hide(Area::Columns, "cpu")];
            let changed = change_layout(&set, Some(name), &edits, &devices()).unwrap();
            assert_eq!(changed.layout, name);
            let touched = Touched::between(&set, &changed.set);
            assert_eq!(touched.layouts[0].1.name, name);
            assert_eq!(touched.layouts.len(), 1, "only what changed is kept");
        }
        // The hidden ID of the layout that is now called Tiny.
        set.switch("simple");
        assert_eq!(switch_layout(&set, "simple").unwrap().layout, "Simple");
    }

    #[test]
    fn an_unknown_layout_lists_the_ones_there_are() {
        let set = LayoutSet::built_ins();
        let error = switch_layout(&set, "Work\n\u{202E}").unwrap_err();
        assert_eq!(
            error.to_string(),
            "There is no layout \"Work\". There are: Full, Simple, Gaming."
        );
        assert_eq!(
            switch_layout(&set, "simple").unwrap().set.active().id,
            "simple"
        );
    }

    #[test]
    fn names_follow_the_same_rules_as_typing() {
        let set = LayoutSet::built_ins();
        let create = |name: &str| create_layout(&set, name, Some("simple"), &[], &devices());
        for name in ["", "  ", "full", &"x".repeat(31), "a\nb"] {
            assert!(matches!(create(name), Err(AssistError::Name(_))), "{name}");
            assert!(rename_layout(&set, "simple", name).is_err(), "{name}");
        }
        let created = create("Work").unwrap();
        assert_eq!(created.set.active().id, "full", "not opened");
        let work = created.set.layouts().last().unwrap();
        assert_eq!(work.name, "Work");
        assert_eq!(work.content, LayoutContent::built_in(BuiltIn::Simple));
        let renamed = rename_layout(&created.set, "work", "Office").unwrap();
        assert_eq!(renamed.layout, "Office");
    }

    #[test]
    fn there_is_a_limit_on_layouts_and_edits() {
        let mut set = LayoutSet::built_ins();
        while set.layouts().len() < MAX_LAYOUTS {
            set.create_from_active();
        }
        let more = create_layout(&set, "One more", None, &[], &devices());
        assert_eq!(more, Err(AssistError::TooManyLayouts));
        let edits = vec![Edit::ViewAll(true); MAX_EDITS + 1];
        assert_eq!(change(&set, &edits), Err(AssistError::TooManyEdits));
        assert!(change(&set, &edits[1..]).is_ok());
    }

    #[test]
    fn devices_are_known_only_by_alias() {
        let names = devices();
        let aliases: Vec<&str> = names.all().iter().map(|named| &*named.alias).collect();
        assert_eq!(
            aliases,
            ["CPU", "RAM", "Disk 0", "Disk 1", "Network 0", "GPU 0"]
        );
        assert!(names.all().iter().all(|named| named.title.is_none()));
        assert_eq!(names.alias("disk:Secret HDD"), Some("Disk 1"));
        let set = LayoutSet::built_ins();
        // Real names are neither accepted nor given away.
        for asked in ["disk:Secret HDD", "Secret HDD", "Disk 7"] {
            let error = change(&set, &[Edit::HideDevice(asked.to_string())]).unwrap_err();
            let text = error.to_string().replace(&format!("\"{asked}\""), "");
            assert!(
                !text.contains("Secret") && !text.contains("home-lan"),
                "{text}"
            );
            assert!(text.contains("Disk 0, Disk 1"));
        }
        let changed = change(&set, &[Edit::HideDevice("disk 1".to_string())]).unwrap();
        let page = &changed.set.active().content.performance;
        assert!(page.hidden.contains("disk:Secret HDD"));
    }

    #[test]
    fn shared_names_appear_next_to_the_alias() {
        let titles = BTreeMap::from([("disk:Secret HDD".to_string(), "Secret HDD".to_string())]);
        let names = DeviceNames::new(&present(), Some(&titles));
        assert_eq!(names.all()[3].alias, "Disk 1");
        assert_eq!(names.all()[3].title.as_deref(), Some("Secret HDD"));
        assert_eq!(names.all()[2].title, None);
    }

    #[test]
    fn one_device_can_differ_and_only_with_its_own_parts() {
        let set = LayoutSet::built_ins();
        let only = |area: Area, part: &str, device: &str| Edit::Hide {
            area,
            part: part.to_string(),
            device: Some(device.to_string()),
        };
        let numbers = Area::Numbers(DeviceKind::Disk);
        let changed = change(&set, &[only(numbers, "model", "Disk 0")]).unwrap();
        let content = &changed.set.active().content;
        assert!(content.shows(numbers, "model"));
        let first = Scope::Device("disk:Secret SSD 990".to_string());
        assert!(!content.shows_for(numbers, "model", &first));
        for edit in [
            only(numbers, "model", "GPU 0"),
            only(Area::Columns, "cpu", "Disk 0"),
        ] {
            assert!(change(&set, &[edit]).is_err());
        }
    }

    #[test]
    fn values_out_of_range_are_refused() {
        let set = LayoutSet::built_ins();
        let width = |area: Area, column: &str, width: f32| Edit::Width {
            area,
            column: column.to_string(),
            width,
        };
        for bad in [f32::NAN, f32::INFINITY, -5.0, 5000.0] {
            assert!(change(&set, &[width(Area::Columns, "cpu", bad)]).is_err());
        }
        assert!(change(&set, &[width(Area::Toolbar, "end", 90.0)]).is_err());
        let changed = change(&set, &[width(Area::Columns, "name", 300.0)]).unwrap();
        assert!(!changed.set.active().content.name_auto_grow);
        let sort = |area: Area, column: &str| Edit::Sort {
            area,
            column: column.to_string(),
            descending: true,
        };
        assert!(change(&set, &[sort(Area::Columns, "ram")]).is_ok());
        assert!(change(&set, &[sort(Area::Columns, "command_line")]).is_err());
        assert!(change(&set, &[sort(Area::ServicesColumns, "name")]).is_err());
    }

    #[test]
    fn every_part_can_be_reached_and_nothing_else() {
        let set = LayoutSet::built_ins();
        for spec in catalog() {
            let edits = [show(spec.area, spec.id, Some(0))];
            let changed = change(&set, &edits).unwrap();
            assert!(changed.ignored.is_empty());
            assert!(changed.set.active().content.shows(spec.area, spec.id));
        }
    }

    #[test]
    fn a_request_can_be_taken_back() {
        let start = LayoutSet::built_ins();
        let first = change(&start, &[hide(Area::Columns, "gpu")]).unwrap().set;
        let second = create_layout(&first, "Work", None, &[], &devices())
            .unwrap()
            .set;
        let third = switch_layout(&second, "work").unwrap().set;
        let fourth = rename_layout(&third, "simple", "Tiny").unwrap().set;
        // One after the other, newest first.
        assert_eq!(
            Touched::between(&third, &fourth).take_back(&fourth),
            Some(third.clone())
        );
        assert_eq!(
            Touched::between(&second, &third).take_back(&third),
            Some(second.clone())
        );
        assert_eq!(
            Touched::between(&first, &second).take_back(&second),
            Some(first.clone())
        );
        assert_eq!(
            Touched::between(&start, &first).take_back(&first),
            Some(start)
        );
        // The new layout goes away also while it is open.
        let back = Touched::between(&first, &third).take_back(&third).unwrap();
        assert_eq!(back, first);
    }

    #[test]
    fn taking_back_never_discards_later_changes() {
        let before = LayoutSet::built_ins();
        let edits = [hide(Area::Columns, "gpu")];
        let after = change_layout(&before, Some("gaming"), &edits, &devices())
            .unwrap()
            .set;
        // The person changed another layout and opened it. Both stay.
        let mut current = after.clone();
        current.switch("simple");
        current.hide(Area::Columns, "disk").unwrap();
        let back = Touched::between(&before, &after)
            .take_back(&current)
            .unwrap();
        assert_eq!(back.active().id, "simple");
        assert!(!back.active().content.shows(Area::Columns, "disk"));
        assert_eq!(back.layouts()[2], before.layouts()[2]);
        // The same layout: nothing is taken back.
        current.switch("gaming");
        current.set_width(Area::Columns, "cpu", 99.0);
        assert_eq!(Touched::between(&before, &after).take_back(&current), None);
        current.delete_active().unwrap();
        assert_eq!(Touched::between(&before, &after).take_back(&current), None);
    }

    #[test]
    fn restoring_brings_back_a_deleted_layout() {
        let mut set = LayoutSet::built_ins();
        let gaming = set.layouts()[2].clone();
        set.switch("gaming");
        set.hide(Area::Columns, "gpu").unwrap();
        set.restore(gaming.clone());
        assert_eq!(set.layouts()[2], gaming);
        assert_eq!(set.active().id, "gaming");
        set.delete_active().unwrap();
        set.restore(gaming.clone());
        assert_eq!(set.layouts().last(), Some(&gaming));
        // Its name went to another layout in the meantime.
        set.switch("gaming");
        set.delete_active().unwrap();
        set.rename_active("Gaming").unwrap();
        set.restore(gaming);
        assert_eq!(set.layouts().last().unwrap().name, "Gaming 2");
    }
}
