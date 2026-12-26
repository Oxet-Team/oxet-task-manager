//! What a tool is told about Oxet: its parts and layouts. Devices only appear
//! under neutral names, and nothing here says what is running.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use tm_core::{
    Area, COMMAND_AREAS, DeviceKind, DeviceNames, GraphSize, Layout, LayoutContent, LayoutSet,
    ListSide, Page, SavedSort, Scope, Side, TabStyle, catalog, own_parts,
};

const PAGES: [(Page, &str); 4] = [
    (Page::Processes, "Processes"),
    (Page::Performance, "Performance"),
    (Page::Details, "Details"),
    (Page::Services, "Services"),
];

/// Answer for `get_parts`.
pub fn parts(devices: &DeviceNames) -> Value {
    let areas: Vec<Value> = Area::ALL
        .into_iter()
        .map(|area| {
            let page = PAGES.iter().find(|(page, _)| area.page() == Some(*page));
            let parts: Vec<Value> = catalog()
                .iter()
                .filter(|part| part.area == area)
                .map(|part| json!({ "id": part.id, "label": part.label, "about": part.about }))
                .collect();
            json!({
                "area": area.key(),
                "page": page.map_or("every page", |(_, name)| name),
                "parts": parts,
            })
        })
        .collect();
    let commands: Vec<Value> = own_parts(Area::Menu)
        .iter()
        .map(|part| json!({ "id": part.id, "label": part.label }))
        .collect();
    let devices: Vec<Value> = devices
        .all()
        .iter()
        .map(|named| {
            let mut device = json!({ "device": named.alias, "kind": named.device.kind.id() });
            if let Some(title) = &named.title {
                device["name"] = json!(title);
            }
            if named.device.extra {
                device["about"] = json!("Left out unless it is shown with show_device.");
            }
            device
        })
        .collect();
    json!({
        "areas": areas,
        "devices": devices,
        "own_commands": commands,
        "own_commands_fit_in": COMMAND_AREAS.map(Area::key),
        "tab_sides": Side::ALL.map(Side::id),
        "tab_styles": TabStyle::ALL.map(TabStyle::id),
        "device_list_sides": ListSide::ALL.map(ListSide::id),
        "graph_sizes": GraphSize::ALL.map(GraphSize::id),
        "always_kept": "Settings, one tab, one column that names the row on each table, and one device.",
    })
}

/// Answer for `read_layouts`.
pub fn layouts(set: &LayoutSet, theme: &str, devices: &DeviceNames) -> Value {
    let open = &set.active().id;
    let layouts: Vec<Value> = set
        .layouts()
        .iter()
        .map(|layout| describe(layout, layout.id == *open, devices))
        .collect();
    json!({ "theme": theme, "open": set.active().name, "layouts": layouts })
}

fn describe(layout: &Layout, open: bool, devices: &DeviceNames) -> Value {
    let content = &layout.content;
    let shown: Map<String, Value> = Area::ALL
        .into_iter()
        .map(|area| {
            let shown = ids(content, area, &Scope::Shared);
            (area.key().to_string(), json!(shown))
        })
        .collect();
    json!({
        "name": layout.name,
        "open": open,
        "shows": shown,
        "widths": widths(content),
        "sort": { "columns": sort(&content.sort), "details_columns": sort(&content.details_sort) },
        "tabs": { "side": content.tab_bar.side.id(), "style": content.tab_bar.style.id() },
        "performance": performance(content, devices),
    })
}

/// Only parts Oxet knows. A layout can mention others.
fn ids(content: &LayoutContent, area: Area, scope: &Scope) -> Vec<&'static str> {
    content
        .visible_for(area, scope)
        .iter()
        .map(|part| part.id)
        .collect()
}

fn widths(content: &LayoutContent) -> BTreeMap<&'static str, BTreeMap<&str, f32>> {
    content
        .widths
        .iter()
        .map(|(area, widths)| {
            let known = widths
                .iter()
                .filter(|(column, _)| tm_core::part(*area, column).is_some())
                .map(|(column, width)| (column.as_str(), *width))
                .collect();
            (area.key(), known)
        })
        .collect()
}

fn sort(sort: &SavedSort) -> Value {
    json!({ "part": sort.column, "descending": sort.descending })
}

fn performance(content: &LayoutContent, devices: &DeviceNames) -> Value {
    let page = &content.performance;
    let shown: Vec<&str> = page
        .arrange(&devices.present())
        .iter()
        .filter_map(|id| devices.alias(id))
        .collect();
    let hidden_kinds: Vec<&str> = page.hidden_kinds.iter().map(|kind| kind.id()).collect();
    let sizes: Map<String, Value> = DeviceKind::ALL
        .into_iter()
        .map(|kind| {
            let size = content.graph_size(kind, &Scope::Shared);
            (kind.id().to_string(), json!(size.id()))
        })
        .collect();
    let own: Map<String, Value> = devices
        .all()
        .iter()
        .filter(|named| page.own.contains_key(&named.device.id))
        .map(|named| {
            let scope = Scope::Device(named.device.id.clone());
            let kind = named.device.kind;
            let shows: Map<String, Value> = kind
                .areas()
                .into_iter()
                .filter(|area| Area::ALL.contains(area))
                .map(|area| (area.key().to_string(), json!(ids(content, area, &scope))))
                .collect();
            let setup = json!({
                "shows": shows,
                "graph_size": content.graph_size(kind, &scope).id(),
            });
            (named.alias.clone(), setup)
        })
        .collect();
    json!({
        "device_list": page.list_side.id(),
        "view_all": page.view_all,
        "all_adapters": page.show_all_adapters,
        "devices_shown": shown,
        "hidden_kinds": hidden_kinds,
        "graph_sizes": sizes,
        "devices_with_their_own_setup": own,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::{DeviceRef, own_part_id, set_own_part};

    fn present() -> Vec<DeviceRef> {
        [
            ("cpu", DeviceKind::Cpu, false),
            ("disk:Secret SSD", DeviceKind::Disk, false),
            ("disk:Secret HDD", DeviceKind::Disk, false),
            ("network:home-lan", DeviceKind::Network, true),
        ]
        .map(|(id, kind, extra)| DeviceRef {
            id: id.to_string(),
            kind,
            extra,
        })
        .to_vec()
    }

    #[test]
    fn no_real_device_name_gets_out_unless_shared() {
        let mut set = LayoutSet::built_ins();
        let only = Scope::Device("disk:Secret HDD".to_string());
        set.hide_in(&only, Area::Numbers(DeviceKind::Disk), "model")
            .unwrap();
        set.hide_device("disk:Secret SSD", &present()).unwrap();
        // One that is unplugged right now.
        set.set_performance(|page| page.order.push("disk:Secret USB".to_string()));
        let names = DeviceNames::new(&present(), None);
        let text = format!("{}{}", parts(&names), layouts(&set, "dark", &names));
        assert!(!text.contains("Secret") && !text.contains("home-lan"));
        let page = &layouts(&set, "dark", &names)["layouts"][0]["performance"];
        assert_eq!(page["devices_shown"], json!(["CPU", "Disk 1"]));
        let own = &page["devices_with_their_own_setup"]["Disk 1"]["shows"]["disk_numbers"];
        assert!(!own.as_array().unwrap().contains(&json!("model")));
        let titles = BTreeMap::from([("disk:Secret HDD".to_string(), "My disk".to_string())]);
        let shared = parts(&DeviceNames::new(&present(), Some(&titles)));
        assert_eq!(shared["devices"][2]["name"], "My disk");
        assert_eq!(shared["devices"][1]["name"], Value::Null);
    }

    #[test]
    fn everything_that_can_be_changed_is_described() {
        set_own_part("one", "Zip it");
        let all = parts(&DeviceNames::new(&present(), None));
        let areas = all["areas"].as_array().unwrap();
        assert_eq!(areas.len(), Area::ALL.len());
        let count: usize = areas
            .iter()
            .map(|area| area["parts"].as_array().unwrap().len())
            .sum();
        assert_eq!(count, catalog().len());
        assert_eq!(
            all["own_commands"],
            json!([{ "id": own_part_id("one"), "label": "Zip it" }])
        );
    }

    #[test]
    fn layouts_are_described_in_order() {
        let mut set = LayoutSet::built_ins();
        set.switch("gaming");
        set.show(Area::Menu, "command:from-another-pc");
        set.set_width(Area::Columns, "cpu", 90.0);
        let all = layouts(&set, "system", &DeviceNames::new(&present(), None));
        assert_eq!(
            (&all["open"], &all["theme"]),
            (&json!("Gaming"), &json!("system"))
        );
        let gaming = &all["layouts"][2];
        assert_eq!(gaming["open"], true);
        assert_eq!(gaming["widths"]["columns"]["cpu"], 90.0);
        let columns: Vec<&str> = set
            .active()
            .content
            .visible(Area::Columns)
            .iter()
            .map(|part| part.id)
            .collect();
        assert_eq!(gaming["shows"]["columns"], json!(columns));
        assert!(!all.to_string().contains("another-pc"));
    }
}
