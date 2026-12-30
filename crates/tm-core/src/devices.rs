//! Which devices the Performance page shows, in which order, and which of
//! them have a setup of their own.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::model::DevicesSnapshot;
use crate::parts::{Area, DeviceKind};

impl DeviceKind {
    /// Start of the saved ID of every device of this kind.
    const fn prefix(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Ram => "ram",
            Self::Disk => "disk",
            Self::Network => "network",
            Self::Gpu => "gpu",
        }
    }

    /// Name used in layout files.
    pub const fn id(self) -> &'static str {
        self.prefix()
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// Kind of a saved device, even while it is unplugged.
    pub fn of_device(id: &str) -> Option<Self> {
        let prefix = id.split(':').next().unwrap_or(id);
        Self::from_id(prefix)
    }

    /// Several devices of one kind, as in "Hide all disks".
    pub const fn plural(self) -> &'static str {
        match self {
            Self::Cpu => "CPUs",
            Self::Ram => "RAM",
            Self::Disk => "disks",
            Self::Network => "network adapters",
            Self::Gpu => "GPUs",
        }
    }

    pub const fn singular(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Ram => "RAM",
            Self::Disk => "disk",
            Self::Network => "adapter",
            Self::Gpu => "GPU",
        }
    }

    /// Areas that describe a device page of this kind.
    pub const fn areas(self) -> [Area; 3] {
        [
            Area::Sections(self),
            Area::Graphs(self),
            Area::Numbers(self),
        ]
    }
}

/// A device that is present right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRef {
    /// Saved in layouts, so it stays the same across restarts.
    pub id: String,
    pub kind: DeviceKind,
    /// A network adapter that is left out unless someone asks for it.
    pub extra: bool,
}

/// Present devices in their default order: CPU, RAM, disks, adapters, GPUs.
///
/// Windows numbers disks and GPUs anew when hardware or drivers change, and a
/// GPU's own ID changes with every restart, so both are remembered by model.
/// Two of the same model are told apart by their order.
pub fn device_refs(devices: &DevicesSnapshot) -> Vec<DeviceRef> {
    let single = |kind: DeviceKind| DeviceRef {
        id: kind.prefix().to_string(),
        kind,
        extra: false,
    };
    let mut refs = vec![single(DeviceKind::Cpu), single(DeviceKind::Ram)];
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut by_model = |kind: DeviceKind, model: &str, extra: bool| {
        let model = if model.trim().is_empty() {
            "unknown"
        } else {
            model.trim()
        };
        let base = format!("{}:{model}", kind.prefix());
        let count = seen.entry(base.clone()).or_insert(0);
        *count += 1;
        DeviceRef {
            id: if *count == 1 {
                base
            } else {
                format!("{base}#{count}")
            },
            kind,
            extra,
        }
    };
    for disk in &devices.disks {
        refs.push(by_model(DeviceKind::Disk, &disk.model, false));
    }
    for network in &devices.networks {
        refs.push(by_model(
            DeviceKind::Network,
            &network.key,
            network.is_extra,
        ));
    }
    for gpu in &devices.gpus {
        refs.push(by_model(DeviceKind::Gpu, &gpu.name, false));
    }
    refs
}

/// Where the device list is on the Performance page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListSide {
    /// Left, or on top in small windows.
    #[default]
    Automatic,
    Left,
    Right,
    Top,
    Bottom,
}

impl ListSide {
    pub const ALL: [Self; 5] = [
        Self::Automatic,
        Self::Left,
        Self::Right,
        Self::Top,
        Self::Bottom,
    ];

    /// Name used in layout files.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Top => "Top",
            Self::Bottom => "Bottom",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|side| side.id() == id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl GraphSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    /// Name used in layout files.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::Medium => "Medium",
            Self::Large => "Large",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|size| size.id() == id)
    }
}

/// Setup of one device that no longer follows the others of its kind.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DeviceSetup {
    pub lists: BTreeMap<Area, Vec<String>>,
    pub graph_size: GraphSize,
}

/// Which device pages a change applies to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Scope {
    /// Every device of the kind that has no setup of its own.
    #[default]
    Shared,
    /// Only this device.
    Device(String),
}

/// The Performance page of a layout, apart from its part lists.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PerformanceSetup {
    pub list_side: ListSide,
    pub view_all: bool,
    pub show_all_adapters: bool,
    /// Order chosen by the user. Devices that are missing right now stay in it.
    pub order: Vec<String>,
    pub hidden: BTreeSet<String>,
    /// Shown even though it, or its kind, would be left out.
    pub added: BTreeSet<String>,
    /// Kinds hidden as a whole, including devices added later.
    pub hidden_kinds: BTreeSet<DeviceKind>,
    pub graph_size: BTreeMap<DeviceKind, GraphSize>,
    pub own: BTreeMap<String, DeviceSetup>,
}

impl PerformanceSetup {
    pub fn shows(&self, device: &DeviceRef) -> bool {
        if self.hidden.contains(&device.id) {
            return false;
        }
        self.added.contains(&device.id)
            || (!self.hidden_kinds.contains(&device.kind)
                && (!device.extra || self.show_all_adapters))
    }

    /// Forget everything about single devices that other PCs do not have.
    /// Returns whether that was anything.
    pub(crate) fn forget_devices(&mut self) -> bool {
        let everywhere = |id: &str| ["cpu", "ram"].contains(&id);
        let before = self.clone();
        self.order.retain(|id| everywhere(id));
        self.hidden.retain(|id| everywhere(id));
        self.added.retain(|id| everywhere(id));
        self.own.retain(|id, _| everywhere(id));
        *self != before
    }

    /// Show every device there is.
    pub(crate) fn show_everything(&mut self) {
        self.hidden.clear();
        self.hidden_kinds.clear();
    }

    /// IDs of the shown devices, in order.
    pub fn arrange(&self, present: &[DeviceRef]) -> Vec<String> {
        self.full_order(present)
            .into_iter()
            .filter(|id| {
                present
                    .iter()
                    .any(|device| device.id == *id && self.shows(device))
            })
            .collect()
    }

    /// Every known device, present or not. A new one goes after the last of
    /// its kind, or where its kind belongs.
    fn full_order(&self, present: &[DeviceRef]) -> Vec<String> {
        let mut order = self.order.clone();
        for device in present {
            if order.contains(&device.id) {
                continue;
            }
            let last_where = |matches: &dyn Fn(DeviceKind) -> bool| {
                order
                    .iter()
                    .rposition(|id| DeviceKind::of_device(id).is_some_and(matches))
            };
            let after = last_where(&|kind| kind == device.kind)
                .or_else(|| last_where(&|kind| kind < device.kind));
            order.insert(after.map_or(0, |index| index + 1), device.id.clone());
        }
        order
    }

    /// Whether any GPU can be on screen, so its counters are worth reading.
    pub(crate) fn wants_gpu(&self) -> bool {
        !self.hidden_kinds.contains(&DeviceKind::Gpu)
            || self
                .added
                .iter()
                .any(|id| DeviceKind::of_device(id) == Some(DeviceKind::Gpu))
    }

    /// Returns false when it is the last one shown, which stays.
    pub(crate) fn hide(&mut self, id: &str, present: &[DeviceRef]) -> bool {
        let shown = self.arrange(present);
        if !shown.iter().any(|shown| shown == id) {
            return true;
        }
        if shown.len() == 1 {
            return false;
        }
        self.added.remove(id);
        self.hidden.insert(id.to_string());
        // Hiding the only GPU hides the kind, which stops its counters.
        let gpus_left = present
            .iter()
            .any(|device| device.kind == DeviceKind::Gpu && self.shows(device));
        if DeviceKind::of_device(id) == Some(DeviceKind::Gpu) && !gpus_left {
            self.hide_kind(DeviceKind::Gpu, present);
        }
        true
    }

    /// Returns false when nothing else would be left.
    pub(crate) fn hide_kind(&mut self, kind: DeviceKind, present: &[DeviceRef]) -> bool {
        let mut next = self.clone();
        next.hidden_kinds.insert(kind);
        let of_kind = |id: &String| DeviceKind::of_device(id) == Some(kind);
        next.added.retain(|id| !of_kind(id));
        next.hidden.retain(|id| !of_kind(id));
        if !present.is_empty() && next.arrange(present).is_empty() {
            return false;
        }
        *self = next;
        true
    }

    pub(crate) fn show(&mut self, device: &DeviceRef) {
        self.hidden.remove(&device.id);
        if !self.shows(device) {
            self.added.insert(device.id.clone());
        }
    }

    pub(crate) fn show_kind(&mut self, kind: DeviceKind) {
        self.hidden_kinds.remove(&kind);
    }

    /// Move a device to a position counted among the shown ones.
    pub(crate) fn move_to(&mut self, id: &str, to: usize, present: &[DeviceRef]) {
        let mut order = self.full_order(present);
        let Some(from) = order.iter().position(|other| other == id) else {
            return;
        };
        let moved = order.remove(from);
        let shown: Vec<String> = self
            .arrange(present)
            .into_iter()
            .filter(|other| other != id)
            .collect();
        let index = shown
            .get(to)
            .and_then(|next| order.iter().position(|other| other == next))
            .or_else(|| {
                let last = shown.last()?;
                Some(order.iter().position(|other| other == last)? + 1)
            })
            .unwrap_or(order.len());
        order.insert(index, moved);
        if order != self.full_order(present) {
            self.order = order;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiskDeviceSnapshot, GpuDeviceSnapshot, NetworkDeviceSnapshot};

    fn device(id: &str) -> DeviceRef {
        DeviceRef {
            id: id.to_string(),
            kind: DeviceKind::of_device(id).unwrap(),
            extra: id.contains("virtual"),
        }
    }

    fn devices(ids: &[&str]) -> Vec<DeviceRef> {
        ids.iter().map(|id| device(id)).collect()
    }

    const PC: [&str; 6] = [
        "cpu",
        "ram",
        "disk:A",
        "network:lan",
        "network:virtual",
        "gpu:G",
    ];

    #[test]
    fn the_default_is_what_v0_2_0_showed() {
        let setup = PerformanceSetup::default();
        assert_eq!(
            setup.arrange(&devices(&PC)),
            ["cpu", "ram", "disk:A", "network:lan", "gpu:G"]
        );
        let all = PerformanceSetup {
            show_all_adapters: true,
            ..Default::default()
        };
        assert_eq!(all.arrange(&devices(&PC)), PC);
    }

    #[test]
    fn ids_survive_a_restart_and_tell_twins_apart() {
        let disk = |index, model: &str| DiskDeviceSnapshot {
            key: format!("disk-{index}"),
            index,
            model: model.to_string(),
            ..Default::default()
        };
        let snapshot = |disks: Vec<DiskDeviceSnapshot>, gpu_key: &str| DevicesSnapshot {
            disks,
            networks: vec![NetworkDeviceSnapshot {
                key: "{guid}".to_string(),
                is_extra: true,
                ..Default::default()
            }],
            gpus: vec![GpuDeviceSnapshot {
                key: gpu_key.to_string(),
                name: "Card".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let ids = |snapshot: &DevicesSnapshot| -> Vec<String> {
            device_refs(snapshot)
                .into_iter()
                .map(|device| device.id)
                .collect()
        };
        let before = snapshot(
            vec![disk(0, "Fast"), disk(1, "Fast"), disk(2, "")],
            "luid-1",
        );
        assert_eq!(
            ids(&before),
            [
                "cpu",
                "ram",
                "disk:Fast",
                "disk:Fast#2",
                "disk:unknown",
                "network:{guid}",
                "gpu:Card"
            ]
        );
        assert!(device_refs(&before)[5].extra);
        // Other numbers and another GPU ID after a restart.
        let after = snapshot(
            vec![disk(3, "Fast"), disk(5, "Fast"), disk(7, "")],
            "luid-9",
        );
        assert_eq!(ids(&before), ids(&after));
    }

    #[test]
    fn a_new_device_appears_after_its_own_kind() {
        let mut setup = PerformanceSetup::default();
        setup.move_to("gpu:G", 0, &devices(&PC));
        assert_eq!(
            setup.arrange(&devices(&PC)),
            ["gpu:G", "cpu", "ram", "disk:A", "network:lan"]
        );
        let mut more = devices(&PC);
        more.push(device("disk:USB"));
        assert_eq!(
            setup.arrange(&more),
            ["gpu:G", "cpu", "ram", "disk:A", "disk:USB", "network:lan"]
        );
    }

    #[test]
    fn a_hidden_kind_hides_new_devices_too() {
        let mut setup = PerformanceSetup::default();
        assert!(setup.hide_kind(DeviceKind::Disk, &devices(&PC)));
        let mut more = devices(&PC);
        more.push(device("disk:USB"));
        assert!(!setup.arrange(&more).iter().any(|id| id.starts_with("disk")));
        // One of them can still be brought back on its own.
        setup.show(&device("disk:USB"));
        assert!(setup.arrange(&more).contains(&"disk:USB".to_string()));
        assert!(!setup.arrange(&more).contains(&"disk:A".to_string()));
        setup.show_kind(DeviceKind::Disk);
        assert!(setup.arrange(&more).contains(&"disk:A".to_string()));
    }

    #[test]
    fn an_adapter_left_out_by_default_can_be_added_and_hidden() {
        let mut setup = PerformanceSetup::default();
        let shown = |setup: &PerformanceSetup| {
            setup
                .arrange(&devices(&PC))
                .contains(&"network:virtual".to_string())
        };
        setup.show(&device("network:virtual"));
        assert!(shown(&setup));
        setup.hide("network:virtual", &devices(&PC));
        assert!(!shown(&setup));
        // "Show all adapters" does not bring back what someone hid.
        setup.show_all_adapters = true;
        assert!(!shown(&setup));
    }

    #[test]
    fn the_last_device_stays() {
        let present = devices(&["cpu", "ram"]);
        let mut setup = PerformanceSetup::default();
        assert!(setup.hide("ram", &present));
        assert!(!setup.hide("cpu", &present));
        assert!(!setup.hide_kind(DeviceKind::Cpu, &present));
        assert_eq!(setup.arrange(&present), ["cpu"]);
    }

    #[test]
    fn an_unplugged_device_keeps_its_place_and_setup() {
        let with_usb = devices(&["cpu", "ram", "disk:A", "disk:USB"]);
        let without = devices(&["cpu", "ram", "disk:A"]);
        let mut setup = PerformanceSetup::default();
        setup.move_to("disk:USB", 0, &with_usb);
        setup.move_to("ram", 0, &without);
        assert_eq!(setup.arrange(&without), ["ram", "cpu", "disk:A"]);
        assert_eq!(
            setup.arrange(&with_usb),
            ["disk:USB", "ram", "cpu", "disk:A"]
        );
    }

    #[test]
    fn moving_counts_only_shown_devices() {
        let mut setup = PerformanceSetup::default();
        let present = devices(&PC);
        setup.hide("ram", &present);
        setup.move_to("gpu:G", 1, &present);
        assert_eq!(
            setup.arrange(&present),
            ["cpu", "gpu:G", "disk:A", "network:lan"]
        );
        setup.move_to("cpu", 3, &present);
        assert_eq!(
            setup.arrange(&present),
            ["gpu:G", "disk:A", "network:lan", "cpu"]
        );
        let before = setup.clone();
        setup.move_to("cpu", 3, &present);
        assert_eq!(setup, before);
    }

    #[test]
    fn gpu_counters_stop_only_when_no_gpu_is_shown() {
        let present = devices(&PC);
        let mut setup = PerformanceSetup::default();
        assert!(setup.wants_gpu());
        setup.hide("gpu:G", &present);
        assert!(!setup.wants_gpu());
        setup.show(&device("gpu:G"));
        assert!(setup.wants_gpu());
        assert!(setup.arrange(&present).contains(&"gpu:G".to_string()));
    }
}
