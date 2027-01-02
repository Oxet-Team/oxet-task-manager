//! Finding a setting by name: every title in Settings, and the one that was
//! just looked up.

use std::cell::RefCell;

use gpui::{AnyElement, ScrollHandle};

use crate::reveal::{RevealRequest, reveal_marker};

/// Behind the setting that was looked up.
pub(crate) const FOUND_BG: u32 = 0x31363d;

/// Titles of sections and rows, in the order of the page, with other words to
/// find them by.
pub(crate) const SETTINGS: [(&str, &str); 33] = [
    ("Theme", "appearance dark light system color mode"),
    ("Scroll bars", "appearance automatic wide hidden"),
    (
        "Colors",
        "appearance accent background text graphs theme custom",
    ),
    ("Layouts", "simple gaming full rename delete new"),
    ("Customize current layout", "hide move add columns"),
    (
        "Export and import",
        "share save file send friend backup json layouts colors shortcuts",
    ),
    ("Tabs position", "sidebar left right top bottom"),
    ("Tab style", "icons text"),
    ("Switcher position", "layout switcher"),
    ("Built-in layouts", "restore full simple gaming"),
    ("Reset current layout", "original default"),
    ("Reset all settings", "original default"),
    ("Hidden parts", "add back show columns devices"),
    ("Your commands", "own custom command program script"),
    ("Keyboard shortcuts", "keys keybinds hotkeys"),
    ("Files and AI tools", "json skill"),
    ("Load changes made outside Oxet", "files json ai tools"),
    (
        "Permanent priorities",
        "keep always start realtime high low",
    ),
    ("Priority helper", "permanent realtime keep"),
    ("Network use per app", "helper sent received integration"),
    (RUN_AS_ADMIN, "admin elevated restart integration"),
    (
        "Replace Windows Task Manager",
        "taskmgr ctrl+shift+esc integration",
    ),
    ("Refresh interval", "update speed seconds behavior"),
    (
        "Process history",
        "minutes memory graphs preview export behavior",
    ),
    ("Confirm before ending tasks", "ask end task behavior"),
    ("Restore last page and window", "start remember behavior"),
    ("Updates", "new version upgrade github internet"),
    ("New versions", "update automatic tell off github internet"),
    ("Update channel", "stable beta preview test updates"),
    ("Check for updates", "new version upgrade now"),
    ("About", "version"),
    ("Oxet Task Manager", "version about"),
    ("Resource target", "memory telemetry about"),
];

/// Not on the page while Oxet runs as administrator.
pub(crate) const RUN_AS_ADMIN: &str = "Run as administrator";

/// The setting to show.
#[derive(Clone)]
pub(crate) struct FoundSetting {
    pub title: &'static str,
    pub reveal: RevealRequest,
    pub scroll: ScrollHandle,
}

thread_local! {
    static FOUND: RefCell<Option<FoundSetting>> = const { RefCell::new(None) };
}

/// Like the theme, set before each drawing.
pub(crate) fn set_found_setting(found: Option<FoundSetting>) {
    FOUND.set(found);
}

/// Invisible child of the setting with this title, if it was looked up.
pub(crate) fn found_marker(title: &str) -> Option<AnyElement> {
    FOUND.with_borrow(|found| {
        let found = found.as_ref().filter(|found| found.title == title)?;
        Some(reveal_marker(&found.reveal, &found.scroll))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first text after each use of a function.
    fn titles(source: &str, function: &str) -> Vec<String> {
        source
            .split(&format!("{function}("))
            .skip(1)
            .filter_map(|rest| rest.trim_start().strip_prefix('"'))
            .filter_map(|rest| rest.split('"').next())
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn every_setting_can_be_found_and_exists() {
        let sources = [
            include_str!("lib.rs"),
            include_str!("keyboard.rs"),
            include_str!("layout_switcher.rs"),
            include_str!("network_switch.rs"),
            include_str!("outside.rs"),
            include_str!("priority.rs"),
            include_str!("share.rs"),
            include_str!("skill.rs"),
            include_str!("updates.rs"),
        ];
        let on_page: Vec<String> = sources
            .iter()
            .flat_map(|source| {
                let mut found = titles(source, "settings_row");
                found.extend(titles(source, "settings_section"));
                found
            })
            .collect();
        for (title, _) in SETTINGS {
            assert!(on_page.iter().any(|shown| shown == title), "{title}");
        }
        // Headings with nothing of their own, and rows inside a section that
        // can be found.
        let left_out = [
            "Appearance",
            "Integration",
            "Behavior",
            "Change a shortcut",
            "Changes from outside",
            // Only there after the PC was cut off.
            "Realtime is paused",
        ];
        for shown in on_page {
            let known = SETTINGS.iter().any(|(title, _)| *title == shown);
            assert!(known || left_out.contains(&shown.as_str()), "{shown}");
        }
    }
}
