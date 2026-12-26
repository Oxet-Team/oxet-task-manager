//! Changes to layouts that were made outside Oxet.

use std::collections::BTreeMap;

use crate::devices::DeviceRef;
use crate::layout::{Layout, LayoutSet};
use crate::parts::DeviceKind;

/// Neutral names for the devices of this PC, such as "Disk 0". The real ones
/// say a lot about a PC.
pub fn device_aliases(present: &[DeviceRef]) -> Vec<(String, DeviceRef)> {
    let mut counts: BTreeMap<DeviceKind, usize> = BTreeMap::new();
    present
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
            (alias, device.clone())
        })
        .collect()
}

/// What one change from outside did, as little as is needed to take it back.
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

    /// Take the change back, only if what it touched is still as it left it.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::Area;

    fn changed(set: &LayoutSet, id: &str, change: impl FnOnce(&mut LayoutSet)) -> LayoutSet {
        let mut after = set.clone();
        let open = after.active().id.clone();
        after.switch(id);
        change(&mut after);
        after.switch(&open);
        after
    }

    #[test]
    fn only_what_changed_is_taken_back() {
        let before = LayoutSet::built_ins();
        let after = changed(&before, "gaming", |set| {
            set.hide(Area::Columns, "gpu").unwrap()
        });
        let touched = Touched::between(&before, &after);
        assert_eq!(touched.layouts.len(), 1);
        // The person goes on with another layout.
        let now = changed(&after, "simple", |set| {
            set.hide(Area::Columns, "ram").unwrap()
        });
        let undone = touched.take_back(&now).unwrap();
        assert_eq!(undone.layouts()[2], before.layouts()[2]);
        assert_eq!(undone.layouts()[1], now.layouts()[1]);
        // After their own change to the same layout, it stays.
        let now = changed(&after, "gaming", |set| {
            set.hide(Area::Columns, "ram").unwrap()
        });
        assert_eq!(touched.take_back(&now), None);
    }

    #[test]
    fn a_new_layout_goes_away_again() {
        let before = LayoutSet::built_ins();
        let mut after = before.clone();
        after.create_from_active();
        let touched = Touched::between(&before, &after);
        assert_eq!(touched.take_back(&after), Some(before.clone()));
        after.switch("simple");
        assert_eq!(touched.take_back(&after).unwrap().active().id, "simple");
    }

    #[test]
    fn opening_a_layout_is_taken_back_unless_another_is_open_now() {
        let before = LayoutSet::built_ins();
        let mut after = before.clone();
        after.switch("gaming");
        let touched = Touched::between(&before, &after);
        assert_eq!(touched.take_back(&after).unwrap().active().id, "full");
        after.switch("simple");
        assert_eq!(touched.take_back(&after).unwrap().active().id, "simple");
    }

    #[test]
    fn devices_get_neutral_names() {
        let device = |id: &str, kind| DeviceRef {
            id: id.to_string(),
            kind,
            extra: false,
        };
        let present = [
            device("cpu", DeviceKind::Cpu),
            device("disk:Secret", DeviceKind::Disk),
            device("disk:Other", DeviceKind::Disk),
            device("net:x", DeviceKind::Network),
        ];
        let names: Vec<String> = device_aliases(&present)
            .into_iter()
            .map(|(alias, _)| alias)
            .collect();
        assert_eq!(names, ["CPU", "Disk 0", "Disk 1", "Network 0"]);
    }
}
