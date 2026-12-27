//! Settings list of everything the current layout hides, with a way back for
//! each entry.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use tm_core::{Area, DeviceKind, DeviceRef, HiddenPart, Page, PerformanceSetup, Scope};

use crate::reveal::reveal_marker;
use crate::scroll_bar::scroll_bars;
use crate::search_box::{SearchField, search_box};
use crate::theme::rgb;
use crate::{DIM, MUTED, SpikeApp, TEXT, flat_action_button};

/// Something hidden, and what brings it back.
#[derive(Debug, Clone, PartialEq)]
enum Choice {
    Part(HiddenPart),
    Device(DeviceRef),
    Kind(DeviceKind),
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    /// Where it belongs, such as "Details · Columns".
    place: String,
    label: String,
    about: String,
    choice: Choice,
}

fn page_name(page: Option<Page>) -> &'static str {
    match page {
        Some(Page::Processes) => "Processes",
        Some(Page::Performance) => "Performance",
        Some(Page::Details) => "Details",
        Some(Page::Services) => "Services",
        None => "Tabs",
    }
}

fn area_name(area: Area) -> String {
    let kind_name = |kind: DeviceKind| match kind {
        DeviceKind::Disk => "Disks",
        DeviceKind::Network => "Network",
        DeviceKind::Cpu => "CPU",
        DeviceKind::Ram => "RAM",
        DeviceKind::Gpu => "GPU",
    };
    match area {
        Area::Tabs => "Tabs".to_string(),
        Area::Bar => "Tab bar".to_string(),
        Area::Columns | Area::DetailsColumns | Area::ServicesColumns => "Columns".to_string(),
        Area::Toolbar | Area::DetailsToolbar | Area::ServicesToolbar | Area::PerformanceToolbar => {
            "Toolbar".to_string()
        }
        Area::Menu | Area::DetailsMenu => "Menu".to_string(),
        Area::Sections(kind) => format!("{} sections", kind_name(kind)),
        Area::Graphs(kind) => format!("{} graphs", kind_name(kind)),
        Area::Numbers(kind) => format!("{} numbers", kind_name(kind)),
    }
}

/// Every entry that matches the search, parts first. `devices` are the present
/// ones with their titles.
fn entries(
    parts: Vec<HiddenPart>,
    setup: &PerformanceSetup,
    devices: &[(DeviceRef, String)],
    query: &str,
) -> Vec<Entry> {
    let title = |id: &str| {
        devices
            .iter()
            .find(|(device, _)| device.id == id)
            .map_or("A device that is not connected", |(_, title)| title)
            .to_string()
    };
    let parts = parts.into_iter().map(|hidden| {
        let area = hidden.part.area;
        let mut place = match area {
            Area::Tabs | Area::Bar => area_name(area),
            _ => format!("{} · {}", page_name(area.page()), area_name(area)),
        };
        if let Scope::Device(id) = &hidden.scope {
            place = format!("{place} · only {}", title(id));
        }
        Entry {
            place,
            label: hidden.part.label.to_string(),
            about: hidden.part.about.to_string(),
            choice: Choice::Part(hidden),
        }
    });
    let kinds = setup.hidden_kinds.iter().map(|kind| Entry {
        place: "Performance · Devices".to_string(),
        label: format!("All {}", kind.plural()),
        about: "Hidden together, including ones you connect later.".to_string(),
        choice: Choice::Kind(*kind),
    });
    let single = devices
        .iter()
        .filter(|(device, _)| !setup.shows(device) && !setup.hidden_kinds.contains(&device.kind))
        .map(|(device, title)| Entry {
            place: "Performance · Devices".to_string(),
            label: title.clone(),
            about: if device.extra {
                "Left out by default.".to_string()
            } else {
                "Hidden from the device list.".to_string()
            },
            choice: Choice::Device(device.clone()),
        });
    let query = query.trim().to_lowercase();
    parts
        .chain(kinds)
        .chain(single)
        .filter(|entry| {
            query.is_empty()
                || [&entry.label, &entry.place, &entry.about]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&query))
        })
        .collect()
}

impl SpikeApp {
    fn hidden_entries(&self) -> Vec<Entry> {
        let devices: Vec<(DeviceRef, String)> = self
            .present_devices()
            .into_iter()
            .map(|device| {
                let item = device.item;
                let title = if item.detail.is_empty() {
                    item.title
                } else {
                    format!("{} · {}", item.title, item.detail)
                };
                (device.reference, title)
            })
            .collect();
        entries(
            self.layouts.active().content.hidden_parts(),
            self.performance(),
            &devices,
            &self.hidden_query,
        )
    }

    fn bring_back(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        self.update_layouts(cx, |layouts| match &entry.choice {
            Choice::Part(hidden) => layouts.add_back(hidden),
            Choice::Device(device) => {
                layouts.show_device(device);
                layouts.show(Area::Tabs, Page::Performance.tab());
            }
            Choice::Kind(kind) => {
                layouts.show_kind(*kind);
                layouts.show(Area::Tabs, Page::Performance.tab());
            }
        });
        self.show_notice(true, &format!("{} is back.", entry.label), cx);
    }

    /// Keys on the Settings page: typing searches the hidden parts, arrows
    /// choose one and Enter brings it back.
    pub(crate) fn handle_settings_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if !self.hidden_query_focused {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let count = self.hidden_entries().len();
        match event.keystroke.key.as_str() {
            "escape" => {
                self.hidden_query.clear();
                self.hidden_query_focused = false;
            }
            "backspace" => {
                self.hidden_query.pop();
                self.hidden_row = 0;
            }
            "down" => self.hidden_row = (self.hidden_row + 1).min(count.saturating_sub(1)),
            "up" => self.hidden_row = self.hidden_row.saturating_sub(1),
            "enter" => {
                if let Some(entry) = self.hidden_entries().get(self.hidden_row).cloned() {
                    self.bring_back(&entry, cx);
                    self.hidden_row = self.hidden_row.min(count.saturating_sub(2));
                }
            }
            _ => {
                let typed = event
                    .keystroke
                    .key_char
                    .as_deref()
                    .filter(|typed| !typed.chars().any(char::is_control));
                if let Some(typed) = typed
                    && modifiers.control == modifiers.alt
                {
                    self.hidden_query.push_str(typed);
                    self.hidden_row = 0;
                }
            }
        }
        self.hidden_reveal.set(true);
        cx.notify();
    }
}

/// Rows for the Hidden parts section of Settings.
pub(crate) fn hidden_parts_settings(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let entries = app.hidden_entries();
    let mut list = div()
        .id("hidden-parts")
        .flex()
        .flex_col()
        .max_h(px(330.0))
        .track_scroll(&app.part_scrolls.hidden_parts)
        .overflow_y_scroll()
        .rounded_md()
        .bg(rgb(0x202020));
    if entries.is_empty() {
        list = list.child(
            div()
                .p_3()
                .text_color(rgb(DIM))
                .child(if app.hidden_query.is_empty() {
                    "Nothing is hidden in this layout."
                } else {
                    "Nothing hidden matches your search."
                }),
        );
    }
    for (index, entry) in entries.into_iter().enumerate() {
        let chosen = app.hidden_query_focused && app.hidden_row == index;
        let text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .child(
                div()
                    .truncate()
                    .text_color(rgb(TEXT))
                    .child(format!("{}  ({})", entry.label, entry.place)),
            )
            .child(
                div()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(entry.about.clone()),
            );
        let label = format!("Add back {}", entry.label);
        list = list.child(
            div()
                .id(("hidden-part", index))
                .relative()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .gap_4()
                .px_3()
                .py_2()
                .aria_label(label)
                .bg(rgb(if chosen { 0x2c4f72 } else { 0x202020 }))
                .children(
                    chosen
                        .then(|| reveal_marker(&app.hidden_reveal, &app.part_scrolls.hidden_parts)),
                )
                .child(text)
                .child(
                    div()
                        .id(("hidden-part-add", index))
                        .child(flat_action_button(
                            "add-back",
                            "Add back",
                            true,
                            |_, _, _| {},
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| this.bring_back(&entry, cx)),
                        ),
                ),
        );
    }
    vec![
        div()
            .flex()
            .flex_col()
            .gap_3()
            .py_4()
            .child(div().text_xs().text_color(rgb(DIM)).child(
                "Everything the current layout hides, on every page. Adding something back also brings back its page.",
            ))
            .child(search_box(app, SearchField::HiddenParts, cx).w_full())
            .child(scroll_bars(
                "hidden-parts-bar",
                list,
                Some(&app.part_scrolls.hidden_parts),
                None,
            ))
            .into_any_element(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::LayoutSet;

    fn device(id: &str, kind: DeviceKind) -> (DeviceRef, String) {
        let reference = DeviceRef {
            id: id.to_string(),
            kind,
            extra: false,
        };
        (reference, format!("Title of {id}"))
    }

    #[test]
    fn the_list_covers_parts_devices_and_single_device_setups() {
        let disk = device("disk:A", DeviceKind::Disk);
        let devices = [device("cpu", DeviceKind::Cpu), disk.clone()];
        let present: Vec<DeviceRef> = devices.iter().map(|(device, _)| device.clone()).collect();
        let mut set = LayoutSet::built_ins();
        set.hide(Area::DetailsColumns, "path").unwrap();
        let only = Scope::Device("disk:A".to_string());
        set.hide_in(&only, Area::Numbers(DeviceKind::Disk), "model")
            .unwrap();
        set.hide_device("disk:A", &present).unwrap();
        let list = |query: &str| -> Vec<(String, String)> {
            let content = &set.active().content;
            entries(
                content.hidden_parts(),
                &content.performance,
                &devices,
                query,
            )
            .into_iter()
            .map(|entry| (entry.label, entry.place))
            .collect()
        };
        let entry = |label: &str, place: &str| (label.to_string(), place.to_string());
        let all = list("");
        assert!(all.contains(&entry("Path", "Details · Columns")));
        assert!(all.contains(&entry(
            "Model",
            "Performance · Disks numbers · only Title of disk:A"
        )));
        assert_eq!(
            all.last(),
            Some(&entry("Title of disk:A", "Performance · Devices"))
        );
        // The search covers names, places and descriptions.
        assert_eq!(list("PATH")[0].0, "Path");
        assert!(list("details").contains(&entry("Path", "Details · Columns")));
        assert!(list("no such thing").is_empty());
    }

    #[test]
    fn a_kind_hidden_as_a_whole_is_one_entry() {
        let devices = [
            device("cpu", DeviceKind::Cpu),
            device("disk:A", DeviceKind::Disk),
            device("disk:B", DeviceKind::Disk),
        ];
        let mut setup = PerformanceSetup::default();
        setup.hidden_kinds.insert(DeviceKind::Disk);
        let labels: Vec<String> = entries(Vec::new(), &setup, &devices, "")
            .into_iter()
            .map(|entry| entry.label)
            .collect();
        assert_eq!(labels, ["All disks"]);
    }
}
