//! What people can save to a file and take from one: layouts, colors,
//! shortcuts, own commands and settings. They pick each of them, on both
//! sides.
//!
//! A file from someone else is checked as a whole first, and its commands
//! always wait for the person. What decides who gets access to something,
//! such as network use or AI tools, is never in a file.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tm_core::{
    ColorEntries, ColorPart, Colors, DeviceRef, KeyAction, LayoutSet, OwnCommand, Shortcuts,
    Touched, color_entry, one_line,
};

use crate::ThemeMode;
use crate::command_store::{CommandStore, Fit, SharedCommand};
use crate::format::{Mistake, check, layout_shape, setup_shape, without_mark};
use crate::layout_store::{
    LayoutStore, MAX_LAYOUTS, SharedLayout, SwitcherPosition, too_many_layouts, unused_name,
};
use crate::outside::take_back;
use crate::scroll_bar::ScrollBarMode;
use crate::settings_store::line_of;

/// A setting with a few choices. Files name them by the texts here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Setting {
    Theme,
    ScrollBars,
    Switcher,
    Refresh,
    History,
    ConfirmEnd,
    RestorePage,
}

impl Setting {
    pub(crate) const ALL: [Self; 7] = [
        Self::Theme,
        Self::ScrollBars,
        Self::Switcher,
        Self::Refresh,
        Self::History,
        Self::ConfirmEnd,
        Self::RestorePage,
    ];

    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::ScrollBars => "scroll_bars",
            Self::Switcher => "layout_switcher",
            Self::Refresh => "refresh",
            Self::History => "process_history",
            Self::ConfirmEnd => "confirm_end_task",
            Self::RestorePage => "restore_last_page",
        }
    }

    /// As on the Settings page.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::ScrollBars => "Scroll bars",
            Self::Switcher => "Switcher position",
            Self::Refresh => "Refresh interval",
            Self::History => "Process history",
            Self::ConfirmEnd => "Confirm before ending tasks",
            Self::RestorePage => "Restore last page and window",
        }
    }

    pub(crate) const fn values(self) -> &'static [&'static str] {
        match self {
            Self::Theme => &["dark", "light", "system"],
            Self::ScrollBars => &["automatic", "wide", "hidden"],
            Self::Switcher => &["sidebar", "title", "tabs"],
            Self::Refresh => &["1s", "2s", "5s"],
            Self::History => &["1m", "2m", "5m", "10m"],
            Self::ConfirmEnd | Self::RestorePage => &["on", "off"],
        }
    }

    fn label(self, value: &str) -> &'static str {
        match self {
            Self::Theme => match ThemeMode::from_pref(value) {
                ThemeMode::Dark => "Dark",
                ThemeMode::Light => "Light",
                ThemeMode::System => "System",
            },
            Self::ScrollBars => ScrollBarMode::from_pref(value).label(),
            Self::Switcher => match SwitcherPosition::from_pref(value) {
                SwitcherPosition::Sidebar => "With the tabs",
                SwitcherPosition::Title => "Next to title",
                SwitcherPosition::Tabs => "Tabs along the top",
            },
            Self::Refresh => match value {
                "2s" => "2s",
                "5s" => "5s",
                _ => "1s",
            },
            Self::History => match value {
                "1m" => "1m",
                "2m" => "2m",
                "10m" => "10m",
                _ => "5m",
            },
            Self::ConfirmEnd | Self::RestorePage if value == "off" => "Off",
            Self::ConfirmEnd | Self::RestorePage => "On",
        }
    }
}

/// What this Oxet has, besides its commands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mine {
    pub layouts: LayoutSet,
    pub colors: Colors,
    pub shortcuts: Shortcuts,
    pub settings: BTreeMap<Setting, String>,
}

/// One thing that can be picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Pick {
    Layout(usize),
    /// What the layouts say about single devices.
    Devices,
    /// `true` for the light theme.
    Color(bool, ColorPart),
    Shortcut(KeyAction),
    Command(usize),
    Setting(Setting),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Section {
    Layouts,
    DarkColors,
    LightColors,
    Shortcuts,
    Commands,
    Settings,
}

impl Section {
    pub(crate) const ALL: [Self; 6] = [
        Self::Layouts,
        Self::DarkColors,
        Self::LightColors,
        Self::Shortcuts,
        Self::Commands,
        Self::Settings,
    ];

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Layouts => "Layouts",
            Self::DarkColors => "Colors of the dark theme",
            Self::LightColors => "Colors of the light theme",
            Self::Shortcuts => "Keyboard shortcuts",
            Self::Commands => "Commands",
            Self::Settings => "Settings",
        }
    }
}

/// How a pick is shown.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub pick: Pick,
    pub label: String,
    pub about: String,
    pub color: Option<u32>,
    /// It cannot be used on this PC, and `about` says why.
    pub refused: bool,
}

impl Row {
    fn new(pick: Pick, label: &str, about: impl Into<String>) -> Self {
        Self {
            pick,
            label: label.to_string(),
            about: about.into(),
            color: None,
            refused: false,
        }
    }
}

/// Everything that is in a file, or could be.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Setup {
    pub layouts: Vec<SharedLayout>,
    pub colors: ColorEntries,
    /// Keys by action.
    pub shortcuts: BTreeMap<String, String>,
    pub commands: Vec<SharedCommand>,
    pub settings: BTreeMap<Setting, String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SetupFile {
    version: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    layouts: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    theme: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    colors: ColorEntries,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    shortcuts: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    commands: Vec<Value>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    settings: BTreeMap<String, String>,
}

const fn theme_id(light: bool) -> &'static str {
    if light { "light" } else { "dark" }
}

impl Setup {
    /// Everything this Oxet has. IDs of commands are made up for the file.
    pub(crate) fn of(mine: &Mine, commands: &[OwnCommand]) -> Self {
        let ids: BTreeMap<&str, String> = commands
            .iter()
            .enumerate()
            .map(|(index, command)| (command.id.as_str(), format!("command-{}", index + 1)))
            .collect();
        let layouts = mine.layouts.layouts().iter();
        Self {
            layouts: layouts
                .map(|layout| SharedLayout {
                    name: layout.name.clone(),
                    content: layout.content.for_others(true, |id| ids.get(id).cloned()),
                })
                .collect(),
            colors: mine.colors.entries(),
            shortcuts: mine.shortcuts.entries(),
            commands: commands
                .iter()
                .map(|command| SharedCommand {
                    command: OwnCommand {
                        id: ids[command.id.as_str()].clone(),
                        ..command.clone()
                    },
                    fit: Fit::Good,
                })
                .collect(),
            settings: mine.settings.clone(),
        }
    }

    /// Only what was picked. Buttons of commands that were not are taken out
    /// of the layouts.
    pub(crate) fn only(&self, picked: &BTreeSet<Pick>) -> Self {
        let commands: Vec<SharedCommand> = self
            .commands
            .iter()
            .enumerate()
            .filter(|(index, _)| picked.contains(&Pick::Command(*index)))
            .map(|(_, command)| command.clone())
            .collect();
        let command = |id: &str| {
            let known = |shared: &SharedCommand| shared.command.id == id;
            commands.iter().any(known).then(|| id.to_string())
        };
        let devices = picked.contains(&Pick::Devices);
        let layouts = self
            .layouts
            .iter()
            .enumerate()
            .filter(|(index, _)| picked.contains(&Pick::Layout(*index)))
            .map(|(_, layout)| SharedLayout {
                name: layout.name.clone(),
                content: layout.content.for_others(devices, command),
            })
            .collect();
        let mut colors = self.colors.clone();
        for light in [false, true] {
            if let Some(parts) = colors.get_mut(theme_id(light)) {
                parts.retain(|id, _| {
                    ColorPart::from_id(id)
                        .is_some_and(|part| picked.contains(&Pick::Color(light, part)))
                });
            }
        }
        colors.retain(|_, parts| !parts.is_empty());
        let mut shortcuts = self.shortcuts.clone();
        shortcuts.retain(|id, _| {
            KeyAction::from_id(id).is_some_and(|action| picked.contains(&Pick::Shortcut(action)))
        });
        let mut settings = self.settings.clone();
        settings.retain(|setting, _| picked.contains(&Pick::Setting(*setting)));
        Self {
            layouts,
            colors,
            shortcuts,
            commands,
            settings,
        }
    }

    pub(crate) fn text(&self) -> serde_json::Result<String> {
        let mut settings = self.settings.clone();
        let file = SetupFile {
            version: 1,
            theme: settings.remove(&Setting::Theme),
            layouts: self
                .layouts
                .iter()
                .map(SharedLayout::value)
                .collect::<Result<_, _>>()?,
            colors: self.colors.clone(),
            shortcuts: self.shortcuts.clone(),
            commands: self
                .commands
                .iter()
                .map(SharedCommand::value)
                .collect::<Result<_, _>>()?,
            settings: settings
                .into_iter()
                .map(|(setting, value)| (setting.id().to_string(), value))
                .collect(),
        };
        serde_json::to_string_pretty(&file)
    }

    /// Everything in a file from someone else. `name` is that of the file,
    /// for a layout without one. A single layout file is fine too, and so are
    /// `settings.json` and `commands.json`.
    pub(crate) fn read(
        text: &str,
        name: &str,
        present: &[DeviceRef],
        commands: &CommandStore,
    ) -> Result<Self, Mistake> {
        let parsed = serde_json::from_str::<Value>(without_mark(text)).ok();
        let has = |key: &str| {
            parsed
                .as_ref()
                .is_some_and(|value| value.get(key).is_some())
        };
        let known = [
            "content",
            "layouts",
            "theme",
            "colors",
            "shortcuts",
            "commands",
            "settings",
        ];
        if parsed.is_some() && !known.into_iter().any(has) {
            return Err(Mistake::new(
                "This is not a file from Oxet: there are no layouts, colors, shortcuts, commands or settings in it.",
            ));
        }
        let one_layout = has("content");
        let shape = if one_layout {
            layout_shape()
        } else {
            setup_shape()
        };
        let value = check(text, &shape, &BTreeSet::new()).map_err(|mut mistake| {
            // It uses something that this version does not know.
            if parsed.is_some() {
                mistake
                    .message
                    .push_str(" If it was made with a newer Oxet, update this one first.");
            }
            mistake
        })?;
        if one_layout {
            return Ok(Self {
                layouts: vec![SharedLayout::read(&value, name, present)?],
                ..Self::default()
            });
        }
        let file: SetupFile =
            serde_json::from_value(value).map_err(|error| Mistake::new(error.to_string()))?;
        if file.layouts.len() > MAX_LAYOUTS {
            return Err(Mistake::new(format!(
                "A file can have at most {MAX_LAYOUTS} layouts."
            )));
        }
        Shortcuts::default()
            .taking(&file.shortcuts)
            .map_err(|mistake| Mistake {
                line: line_of(text, &mistake.action),
                message: mistake.message,
            })?;
        let mut settings: BTreeMap<Setting, String> = Setting::ALL
            .into_iter()
            .filter_map(|setting| Some((setting, file.settings.get(setting.id())?.clone())))
            .collect();
        if let Some(theme) = file.theme {
            settings.insert(Setting::Theme, theme);
        }
        let setup = Self {
            layouts: file
                .layouts
                .iter()
                .map(|layout| SharedLayout::read(layout, "layout", present))
                .collect::<Result<_, _>>()?,
            colors: file.colors,
            shortcuts: file.shortcuts,
            commands: commands.read_shared(&Value::Array(file.commands))?,
            settings,
        };
        if Section::ALL
            .into_iter()
            .all(|section| setup.rows(section, None).is_empty())
        {
            return Err(Mistake::new("There is nothing in this file."));
        }
        Ok(setup)
    }

    /// What can be picked in a section. With `mine`, it is from someone else
    /// and each row says what it would change here.
    pub(crate) fn rows(&self, section: Section, mine: Option<&Mine>) -> Vec<Row> {
        match section {
            Section::Layouts => self.layout_rows(mine),
            Section::DarkColors => self.color_rows(false, mine),
            Section::LightColors => self.color_rows(true, mine),
            Section::Shortcuts => self.shortcut_rows(mine),
            Section::Commands => self
                .commands
                .iter()
                .enumerate()
                .map(|(index, shared)| command_row(index, shared))
                .collect(),
            Section::Settings => {
                let rows = self.settings.iter().map(|(setting, value)| {
                    let label = setting.label(value);
                    let now = mine
                        .and_then(|mine| mine.settings.get(setting))
                        .map(|now| setting.label(now));
                    Row::new(
                        Pick::Setting(*setting),
                        setting.title(),
                        with_now(label, now),
                    )
                });
                rows.collect()
            }
        }
    }

    fn layout_rows(&self, mine: Option<&Mine>) -> Vec<Row> {
        let mut rows: Vec<Row> = self
            .layouts
            .iter()
            .enumerate()
            .map(|(index, layout)| {
                let about = match mine.map(|mine| unused_name(&layout.name, &mine.layouts)) {
                    Some(name) if name != layout.name => format!("Added as {name}"),
                    _ => String::new(),
                };
                Row::new(Pick::Layout(index), &layout.name, about)
            })
            .collect();
        if self
            .layouts
            .iter()
            .any(|layout| layout.content.names_devices())
        {
            let about = match mine {
                Some(_) => "Only matters for devices that this PC has too",
                None => "Names the hardware of this PC",
            };
            rows.push(Row::new(
                Pick::Devices,
                "Choices for single disks, network adapters and GPUs",
                about,
            ));
        }
        rows
    }

    fn color_rows(&self, light: bool, mine: Option<&Mine>) -> Vec<Row> {
        let Some(entries) = self.colors.get(theme_id(light)) else {
            return Vec::new();
        };
        let shown = |color: Option<u32>| match color {
            Some(color) => tm_core::color_text(color),
            None => "the usual color".to_string(),
        };
        // In the order of the Settings page.
        ColorPart::ALL
            .into_iter()
            .filter_map(|part| {
                let color = color_entry(entries.get(part.id())?)?;
                let now = mine.map(|mine| shown(mine.colors.get(light, part)));
                let about = with_now(&shown(color), now.as_deref());
                let row = Row::new(Pick::Color(light, part), part.label(), about);
                Some(Row { color, ..row })
            })
            .collect()
    }

    fn shortcut_rows(&self, mine: Option<&Mine>) -> Vec<Row> {
        // Checked when it was read, and what this Oxet has is always fine.
        let theirs = Shortcuts::default()
            .taking(&self.shortcuts)
            .unwrap_or_default();
        KeyAction::ALL
            .into_iter()
            .filter(|action| self.shortcuts.contains_key(action.id()))
            .map(|action| {
                let shown = |keys: Option<tm_core::Keys>| {
                    keys.map_or_else(|| "no shortcut".to_string(), |keys| keys.label())
                };
                let keys = theirs.keys(action);
                let now = mine.map(|mine| shown(mine.shortcuts.keys(action)));
                let mut about = with_now(&shown(keys.clone()), now.as_deref());
                if let Some(mine) = mine
                    && let Some(keys) = &keys
                    && let Some(other) = mine.shortcuts.taken_by(action, keys)
                    && !self.shortcuts.contains_key(other.id())
                {
                    about.push_str(&format!(". {} loses it", other.label()));
                }
                Row::new(Pick::Shortcut(action), action.label(), about)
            })
            .collect()
    }

    /// Whether a picked layout has a button for a command that is not picked.
    pub(crate) fn loses_buttons(&self, picked: &BTreeSet<Pick>) -> bool {
        let left_out = |id: &str| {
            self.commands.iter().enumerate().any(|(index, shared)| {
                shared.command.id == id && !picked.contains(&Pick::Command(index))
            })
        };
        self.layouts.iter().enumerate().any(|(index, layout)| {
            picked.contains(&Pick::Layout(index))
                && layout.content.commands().into_iter().any(left_out)
        })
    }

    /// Such as "2 layouts, 1 color and 3 settings".
    pub(crate) fn summary(&self) -> String {
        let colors = self.colors.values().map(BTreeMap::len).sum();
        let counts = [
            (self.layouts.len(), "layout"),
            (colors, "color"),
            (self.shortcuts.len(), "shortcut"),
            (self.commands.len(), "command"),
            (self.settings.len(), "setting"),
        ];
        let mut said: Vec<String> = counts
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, what)| match count {
                1 => format!("1 {what}"),
                _ => format!("{count} {what}s"),
            })
            .collect();
        match (said.pop(), said.is_empty()) {
            (Some(last), false) => format!("{} and {last}", said.join(", ")),
            (last, _) => last.unwrap_or_default(),
        }
    }

    /// Take all of this over. When something is wrong, nothing is changed.
    pub(crate) fn add_to(
        self,
        mine: &Mine,
        commands: &mut CommandStore,
        store: &LayoutStore,
        present: &[DeviceRef],
    ) -> Result<(Mine, ImportUndo), Mistake> {
        let mut next = mine.clone();
        next.colors = next.colors.with(&self.colors);
        next.shortcuts = next
            .shortcuts
            .taking(&self.shortcuts)
            .map_err(|mistake| Mistake::new(mistake.message))?;
        next.settings.extend(self.settings);
        if next.layouts.layouts().len() + self.layouts.len() > MAX_LAYOUTS {
            return Err(too_many_layouts());
        }
        // The last thing that can go wrong.
        let (ids, new_commands) = commands.add_shared(&self.commands)?;
        let mut added = Vec::new();
        for layout in self.layouts {
            let shared = SharedLayout {
                name: layout.name,
                content: layout.content.for_others(true, |id| ids.get(id).cloned()),
            };
            added.push(store.add_shared(shared, &mut next.layouts, present)?);
        }
        if let [only] = added.as_slice() {
            next.layouts.switch(only);
        }
        let undo = ImportUndo {
            layouts: Touched::between(&mine.layouts, &next.layouts),
            before: mine.clone(),
            after: next.clone(),
            commands: new_commands,
        };
        Ok((next, undo))
    }
}

/// Such as "Dark, now Light", with a capital at the start.
fn with_now(new: &str, now: Option<&str>) -> String {
    let mut letters = new.chars();
    let first = letters.next().map(|letter| letter.to_ascii_uppercase());
    let start: String = first.into_iter().chain(letters).collect();
    match now {
        Some(now) if now == new => format!("{start}, as now"),
        Some(now) => format!("{start}, now {now}"),
        None => start,
    }
}

fn command_row(index: usize, shared: &SharedCommand) -> Row {
    let command = &shared.command;
    let short = |text: &str, most: usize| one_line(text).chars().take(most).collect::<String>();
    let runs = short(&format!("{} {}", command.program, command.options), 200);
    let about = match &shared.fit {
        Fit::Good => runs.trim_end().to_string(),
        Fit::Known(_) => "You have this one already".to_string(),
        Fit::Missing => {
            "Its program or folder is not on this PC. You can choose another".to_string()
        }
        Fit::Refused(reason) => short(reason, 200),
    };
    let row = Row::new(Pick::Command(index), &short(&command.name, 60), about);
    Row {
        refused: matches!(shared.fit, Fit::Refused(_)),
        ..row
    }
}

/// How to take back everything that one import changed.
#[derive(Debug, Clone)]
pub(crate) struct ImportUndo {
    layouts: Touched,
    before: Mine,
    after: Mine,
    /// IDs of the new commands.
    pub commands: Vec<String>,
}

impl ImportUndo {
    /// `None` when something it changed is different by now.
    pub(crate) fn take_back(&self, now: &Mine) -> Option<Mine> {
        let (before, after) = (&self.before, &self.after);
        let mut settings = now.settings.clone();
        for (setting, old) in &before.settings {
            let new = after.settings.get(setting)?;
            let now = now.settings.get(setting)?;
            settings.insert(*setting, take_back(now, old, new)?);
        }
        Some(Mine {
            layouts: self.layouts.take_back(&now.layouts)?,
            colors: take_back(&now.colors, &before.colors, &after.colors)?,
            shortcuts: take_back(&now.shortcuts, &before.shortcuts, &after.shortcuts)?,
            settings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_store::tests::Folder;
    use tm_core::{
        Approval, Area, DeviceKind, GraphSize, GroupBy, Keys, Layout, Scope, Side, TabBar, TabStyle,
    };

    const PROGRAM: &str = r"C:\Windows\explorer.exe";

    fn mine() -> Mine {
        let settings = Setting::ALL.map(|setting| (setting, setting.values()[0].to_string()));
        Mine {
            layouts: LayoutSet::built_ins(),
            colors: Colors::default(),
            shortcuts: Shortcuts::default(),
            settings: settings.into(),
        }
    }

    fn command(id: &str, name: &str, program: &str) -> OwnCommand {
        OwnCommand {
            id: id.to_string(),
            name: name.to_string(),
            program: program.to_string(),
            options: String::new(),
            folder: String::new(),
            ask: false,
            admin: false,
            approval: Approval::Approved,
        }
    }

    /// A PC with nothing of its own yet.
    struct Pc {
        folder: Folder,
        commands: CommandStore,
        mine: Mine,
    }

    impl Pc {
        fn new(name: &str) -> Self {
            let folder = Folder::new(name);
            let commands = CommandStore::load(folder.0.join("commands.json"));
            Self {
                folder,
                commands,
                mine: mine(),
            }
        }

        fn read(&self, text: &str) -> Result<Setup, String> {
            Setup::read(text, "sent", &present(), &self.commands)
                .map_err(|mistake| mistake.to_string())
        }

        fn add(&mut self, setup: Setup) -> Result<ImportUndo, String> {
            let store = LayoutStore::new(self.folder.0.join("layouts"));
            let (next, undo) = setup
                .add_to(&self.mine, &mut self.commands, &store, &present())
                .map_err(|mistake| mistake.to_string())?;
            self.mine = next;
            Ok(undo)
        }

        fn import(&mut self, text: &str) -> Result<Layout, String> {
            let setup = self.read(text)?;
            self.add(setup.only(&everything(&setup)))?;
            Ok(self.mine.layouts.active().clone())
        }
    }

    fn present() -> [DeviceRef; 3] {
        [
            ("cpu", DeviceKind::Cpu),
            ("ram", DeviceKind::Ram),
            ("disk:Mine", DeviceKind::Disk),
        ]
        .map(|(id, kind)| DeviceRef {
            id: id.to_string(),
            kind,
            extra: false,
        })
    }

    fn everything(setup: &Setup) -> BTreeSet<Pick> {
        let rows = Section::ALL
            .into_iter()
            .flat_map(|section| setup.rows(section, None));
        rows.map(|row| row.pick).collect()
    }

    /// The open layout as a file.
    fn sent(mine: &Mine, commands: &[OwnCommand], devices: bool) -> String {
        let id = &mine.layouts.active().id;
        let layouts = mine.layouts.layouts();
        let index = layouts.iter().position(|layout| layout.id == *id).unwrap();
        let mut picked = BTreeSet::from([Pick::Layout(index)]);
        if devices {
            picked.insert(Pick::Devices);
        }
        Setup::of(mine, commands).only(&picked).text().unwrap()
    }

    #[test]
    fn only_what_was_picked_is_in_the_file() {
        let mut mine = mine();
        mine.colors.set(false, ColorPart::Accent, Some(0x00e0_5a2b));
        mine.colors.set(true, ColorPart::Accent, Some(0x0011_2233));
        mine.shortcuts.clear(KeyAction::Processes);
        let commands = [command("a1", "Look", PROGRAM)];
        let all = Setup::of(&mine, &commands);
        let one = |pick| all.only(&BTreeSet::from([pick]));
        let keys = |pick| {
            let text = one(pick).text().unwrap();
            let value: Value = serde_json::from_str(&text).unwrap();
            let keys = value.as_object().unwrap().keys().cloned();
            keys.filter(|key| key != "version").collect::<Vec<_>>()
        };
        assert_eq!(keys(Pick::Layout(1)), ["layouts"]);
        assert_eq!(keys(Pick::Color(false, ColorPart::Accent)), ["colors"]);
        assert_eq!(keys(Pick::Shortcut(KeyAction::Processes)), ["shortcuts"]);
        assert_eq!(keys(Pick::Command(0)), ["commands"]);
        assert_eq!(keys(Pick::Setting(Setting::Theme)), ["theme"]);
        assert_eq!(keys(Pick::Setting(Setting::Refresh)), ["settings"]);
        let dark = one(Pick::Color(false, ColorPart::Accent));
        assert_eq!(dark.colors.keys().collect::<Vec<_>>(), ["dark"]);
        assert_eq!(one(Pick::Layout(1)).summary(), "1 layout");
        assert_eq!(
            all.summary(),
            "3 layouts, 2 colors, 1 shortcut, 1 command and 7 settings"
        );
        assert_eq!(Setup::default().summary(), "");
    }

    #[test]
    fn everything_arrives_on_another_pc_and_can_be_taken_back() {
        let mut here = mine();
        here.colors.set(false, ColorPart::Accent, Some(0x00e0_5a2b));
        here.shortcuts
            .give(KeyAction::Processes, Keys::parse("ctrl+shift+y").unwrap());
        for setting in Setting::ALL {
            let last = setting.values().last().unwrap().to_string();
            here.settings.insert(setting, last);
        }
        let commands = [command("a1", "Look", PROGRAM)];
        let text = Setup::of(&here, &commands).text().unwrap();

        let mut there = Pc::new("setup-all");
        let before = there.mine.clone();
        let setup = there.read(&text).unwrap();
        let undo = there.add(setup).unwrap();
        assert_eq!(there.mine.colors, here.colors);
        assert_eq!(there.mine.shortcuts, here.shortcuts);
        assert_eq!(there.mine.settings, here.settings);
        assert_eq!(there.mine.layouts.layouts().len(), 6);
        assert_eq!(there.mine.layouts.active().id, before.layouts.active().id);
        assert_eq!(undo.commands.len(), 1);
        assert_eq!(undo.take_back(&there.mine), Some(before));

        // Not after the person changed one of these things themselves.
        let mut changed = there.mine.clone();
        changed.settings.insert(Setting::Refresh, "2s".to_string());
        assert_eq!(undo.take_back(&changed), None);
    }

    #[test]
    fn what_is_not_picked_stays_as_it_is_here() {
        let mut there = Pc::new("setup-some");
        there
            .mine
            .colors
            .set(false, ColorPart::Text, Some(0x0001_0203));
        let text = r##"{ "theme": "light", "settings": { "refresh": "5s" },
            "colors": { "dark": { "accent": "#ff0000", "text": "#00ff00" } } }"##;
        let setup = there.read(text).unwrap();
        let picked = BTreeSet::from([
            Pick::Color(false, ColorPart::Accent),
            Pick::Setting(Setting::Refresh),
        ]);
        there.add(setup.only(&picked)).unwrap();
        let colors = &there.mine.colors;
        assert_eq!(colors.get(false, ColorPart::Accent), Some(0x00ff_0000));
        assert_eq!(colors.get(false, ColorPart::Text), Some(0x0001_0203));
        assert_eq!(there.mine.settings[&Setting::Refresh], "5s");
        assert_eq!(there.mine.settings[&Setting::Theme], "dark");
    }

    #[test]
    fn commands_from_a_file_always_wait_and_keep_their_buttons() {
        let mut here = mine();
        let mut own = Pc::new("setup-command-here");
        own.commands.put(command("a1", "Look", PROGRAM));
        let part = tm_core::part(Area::Menu, "command:a1").unwrap();
        here.layouts.show(Area::Menu, part.id);
        let all = Setup::of(&here, own.commands.all());
        let mut picked = BTreeSet::from([Pick::Layout(0)]);
        assert!(all.loses_buttons(&picked));
        let without = all.only(&picked).text().unwrap();
        assert!(!without.contains("command:") && !without.contains("\"commands\""));
        picked.insert(Pick::Command(0));
        assert!(!all.loses_buttons(&picked));
        let text = all.only(&picked).text().unwrap();
        assert!(!text.contains("approved") && !text.contains("a1"));

        // An approval in the file counts for nothing, not even a right one.
        let mut forged: Value = serde_json::from_str(&text).unwrap();
        own.commands.save().unwrap();
        let saved = std::fs::read_to_string(own.folder.0.join("commands.json")).unwrap();
        let saved: Value = serde_json::from_str(&saved).unwrap();
        forged["commands"][0]["approved"] = saved["commands"][0]["approved"].clone();
        assert!(forged["commands"][0]["approved"].is_string());
        let mut there = Pc::new("setup-command-there");
        let layout = there.import(&forged.to_string()).unwrap();
        let [command] = there.commands.all() else {
            panic!("one command")
        };
        assert_eq!(command.approval, Approval::Waiting);
        let button = format!("command:{}", command.id);
        assert!(layout.content.parts(Area::Menu).contains(&button));

        // The same command again is not a second one.
        there.import(&text).unwrap();
        assert_eq!(there.commands.all().len(), 1);
    }

    #[test]
    fn a_file_cannot_place_a_command_it_does_not_bring() {
        let mut there = Pc::new("setup-trap");
        there.commands.put(command("00ff", "Mine", PROGRAM));
        let text = r#"{ "layouts": [{ "name": "Trap",
            "content": { "menu": ["end", "command:00ff"] } }] }"#;
        let setup = there.read(text).unwrap();
        assert!(!setup.loses_buttons(&everything(&setup)), "nothing to tick");
        let layout = there.import(text).unwrap();
        assert_eq!(layout.content.parts(Area::Menu), ["end"]);
        let alone = r#"{ "name": "Trap", "content": { "menu": ["end", "command:00ff"] } }"#;
        let layout = there.import(alone).unwrap();
        assert_eq!(layout.content.parts(Area::Menu), ["end"]);
    }

    #[test]
    fn commands_that_do_not_fit_this_pc_say_so() {
        let mut there = Pc::new("setup-fit");
        there.commands.put(command("mine", "Look", PROGRAM));
        let file = |program: &str, name: &str| {
            serde_json::json!({ "commands": [{ "name": name, "program": program }] }).to_string()
        };
        let fit = |program: &str, name: &str| {
            let mut setup = there.read(&file(program, name)).unwrap();
            let row = setup.rows(Section::Commands, None).remove(0);
            (setup.commands.remove(0).fit, row.refused)
        };
        assert_eq!(fit(PROGRAM, "Other"), (Fit::Good, false));
        let known = Fit::Known("mine".to_string());
        assert_eq!(fit(PROGRAM, "Look"), (known, false));
        let missing = r"C:\Users\someone\tool.exe";
        assert_eq!(fit(missing, "Tool"), (Fit::Missing, false));
        for (program, name) in [
            (r"\\server\share\a.exe", "Far"),
            (r"C:\letter.txt", "Text"),
            (missing, "Hidden\u{202E}"),
        ] {
            let (fit, refused) = fit(program, name);
            assert!(matches!(fit, Fit::Refused(_)) && refused, "{name}: {fit:?}");
        }
        let many = vec![serde_json::json!({ "name": "A", "program": missing }); 101];
        let many = serde_json::json!({ "commands": many }).to_string();
        assert!(there.read(&many).unwrap_err().contains("at most 100"));
    }

    #[test]
    fn nothing_is_changed_when_too_many_commands_would_wait() {
        let mut there = Pc::new("setup-many");
        let commands: Vec<Value> = (0..21)
            .map(|number| serde_json::json!({ "name": format!("C{number}"), "program": PROGRAM }))
            .collect();
        let text = serde_json::json!({ "theme": "light", "commands": commands }).to_string();
        let before = there.mine.clone();
        let setup = there.read(&text).unwrap();
        assert!(there.add(setup).unwrap_err().contains("At most 20"));
        assert_eq!(there.mine, before);
        assert!(there.commands.all().is_empty());
    }

    #[test]
    fn rows_say_what_would_change_here() {
        let mut there = Pc::new("setup-rows");
        there
            .mine
            .colors
            .set(false, ColorPart::Accent, Some(0x0001_0203));
        let keys = KeyAction::Performance.default().unwrap();
        let text = serde_json::json!({
            "layouts": [{ "name": "Gaming" }, { "name": "Raid" }],
            "theme": "dark",
            "colors": { "dark": { "accent": "#ff0000", "cpu": "default" } },
            "shortcuts": { "processes": keys.id() },
            "settings": { "refresh": "5s" },
        });
        let setup = there.read(&text.to_string()).unwrap();
        let about = |section| {
            let rows = setup.rows(section, Some(&there.mine));
            rows.into_iter().map(|row| row.about).collect::<Vec<_>>()
        };
        assert_eq!(about(Section::Layouts), ["Added as Gaming 2", ""]);
        let usual = "The usual color, as now".to_string();
        assert_eq!(
            about(Section::DarkColors),
            ["#ff0000, now #010203".to_string(), usual]
        );
        assert_eq!(about(Section::Settings), ["Dark, as now", "5s, now 1s"]);
        let shortcut = about(Section::Shortcuts).remove(0);
        assert!(shortcut.starts_with(&keys.label()), "{shortcut}");
        assert!(shortcut.ends_with(". Performance loses it"), "{shortcut}");
    }

    #[test]
    fn oxets_own_files_can_be_imported_too() {
        let there = Pc::new("setup-own-files");
        let settings = r##"{ "version": 1, "theme": "light", "open_layout": "full",
            "colors": { "light": { "accent": "#ff0000" } } }"##;
        assert_eq!(
            there.read(settings).unwrap().summary(),
            "1 color and 1 setting"
        );
        let commands = serde_json::json!({ "version": 1, "commands": [
            { "id": "a1", "name": "Look", "program": PROGRAM, "approved": "x" }] });
        let setup = there.read(&commands.to_string()).unwrap();
        assert_eq!(setup.summary(), "1 command");
    }

    #[test]
    fn a_file_with_a_mistake_is_refused_with_a_reason() {
        let there = Pc::new("setup-refused");
        let newer = "If it was made with a newer Oxet, update this one first.";
        let cases = [
            ("{ \"content\": ", "not valid JSON", false),
            ("{}", "This is not a file from Oxet", false),
            ("[1]", "This is not a file from Oxet", false),
            (
                r#"{ "name": "site", "scripts": {} }"#,
                "This is not a file from Oxet",
                false,
            ),
            (
                r#"{ "layouts": [] }"#,
                "There is nothing in this file.",
                false,
            ),
            (
                r#"{ "content": { "columns": ["name", "npu"] } }"#,
                "\"npu\"",
                true,
            ),
            (
                r#"{ "layouts": [{ "content": { "columns": ["npu"] } }] }"#,
                "\"npu\"",
                true,
            ),
            (r#"{ "version": 2, "content": {} }"#, "has to be 1", true),
            (r#"{ "version": 2, "theme": "dark" }"#, "has to be 1", true),
            (
                r#"{ "content": { "tabs": [] } }"#,
                "Keep at least one tab.",
                false,
            ),
            (
                r#"{ "settings": { "refresh": "9s" } }"#,
                "Possible: 1s, 2s, 5s",
                true,
            ),
            (
                r#"{ "settings": { "load_outside": "on" } }"#,
                "\"load_outside\"",
                true,
            ),
            (
                r#"{ "colors": { "dark": { "accent": "red" } } }"#,
                "has to be a color",
                true,
            ),
            (
                r#"{ "shortcuts": { "processes": "banana+x" } }"#,
                "has to be keys",
                false,
            ),
            (
                "{ \"shortcuts\": {\n\"performance\": \"ctrl+shift+y\",\n\"processes\": \"ctrl+shift+y\" } }",
                "Line 3: \"performance\" uses ctrl+shift+y too.",
                false,
            ),
            (
                r#"{ "commands": [{ "id": "a", "name": "A" }, { "id": "a", "name": "B" }] }"#,
                "Two commands",
                false,
            ),
        ];
        for (text, reason, hint) in cases {
            let refused = there.read(text).unwrap_err();
            assert!(refused.contains(reason), "{refused}");
            assert_eq!(refused.contains(newer), hint, "{refused}");
        }
    }

    #[test]
    fn a_shared_layout_arrives_as_it_was() {
        let mut here = mine();
        let set = &mut here.layouts;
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
        let text = sent(&here, &[], false);
        let original = here.layouts.active().clone();

        let mut there = Pc::new("setup-layout");
        let layout = there.import(&text).unwrap();
        assert_eq!(layout.name, "Büro");
        assert_eq!(layout.content, original.content);
        assert_eq!(layout.original.as_ref(), Some(&original.content));
        assert_eq!((layout.built_in, layout.edited), (None, false));
        // Again, it is one more layout and replaces nothing.
        let again = there.import(&text).unwrap();
        assert_eq!(again.name, "Büro 2");
        assert_ne!(again.id, layout.id);
        assert_eq!(there.mine.layouts.layouts().len(), 5);
    }

    #[test]
    fn devices_are_only_named_when_that_was_picked() {
        let mut here = mine();
        let secret = Scope::Device("disk:Secret 990".to_string());
        here.layouts
            .set_graph_size(&secret, DeviceKind::Disk, GraphSize::Small);
        let office = Scope::Device("network:Office".to_string());
        here.layouts
            .set_graph_size(&office, DeviceKind::Network, GraphSize::Small);
        let quiet = sent(&here, &[], false);
        assert!(!quiet.contains("Secret") && !quiet.contains("Office"));
        let named = sent(&here, &[], true);
        assert!(named.contains("Secret 990") && named.contains("Office"));
        let mut there = Pc::new("setup-devices");
        let layout = there.import(&named).unwrap();
        assert!(layout.content.names_devices());
        // They can also be left out on the other side.
        let setup = there.read(&named).unwrap();
        there.add(setup.only(&[Pick::Layout(0)].into())).unwrap();
        let layout = there.mine.layouts.active();
        assert!(!layout.content.names_devices());
    }

    #[test]
    fn oxet_never_refuses_a_file_it_exported() {
        let mut here = mine();
        here.layouts.set_graph_size(
            &Scope::Device("cpu".to_string()),
            DeviceKind::Cpu,
            GraphSize::Small,
        );
        let mut layout = here.layouts.active().clone();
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
        here.layouts.restore(layout);
        let text = sent(&here, &[], true);
        let layout = Pc::new("setup-odd").import(&text).unwrap();
        assert_eq!(layout.name, "Raid night");
        let own = &layout.content.performance.own["cpu"];
        assert_eq!(own.graph_size, GraphSize::Small);
        // Only one of two shortcuts that traded places.
        let mut here = mine();
        let keys = KeyAction::Performance.default().unwrap();
        here.shortcuts.give(KeyAction::Processes, keys);
        let one = BTreeSet::from([Pick::Shortcut(KeyAction::Processes)]);
        let text = Setup::of(&here, &[]).only(&one).text().unwrap();
        assert!(Pc::new("setup-odd-keys").import(&text).is_ok());
    }

    #[test]
    fn a_layout_for_devices_this_pc_lacks_still_shows_something() {
        let mut there = Pc::new("setup-lacks");
        let text = r#"{ "content": { "pages": { "performance": {
            "hidden": ["cpu"], "hidden_kinds": ["ram", "disk", "network"] } } } }"#;
        let layout = there.import(text).unwrap();
        assert!(layout.content.performance.hidden_kinds.is_empty());
        assert!(layout.content.performance.hidden.is_empty());
        // Names from a PC with more disks.
        let text = r#"{ "content": { "pages": { "performance": {
            "hidden": ["Disk 7", "RAM"] } } } }"#;
        let layout = there.import(text).unwrap();
        let hidden: Vec<&String> = layout.content.performance.hidden.iter().collect();
        assert_eq!(hidden, ["ram"]);
        assert_eq!(layout.name, "Sent 2");
    }

    #[test]
    fn an_import_never_takes_the_file_of_another_layout() {
        let mut there = Pc::new("setup-taken");
        let layouts = there.folder.0.join("layouts");
        std::fs::create_dir_all(&layouts).unwrap();
        // Damaged, or added while Oxet was not looking.
        std::fs::write(layouts.join("layout-1.json"), "theirs").unwrap();
        let layout = there.import(r#"{ "content": {} }"#).unwrap();
        assert_eq!(layout.id, "layout-2");
    }

    #[test]
    fn at_most_fifty_layouts_and_then_nothing_is_added() {
        let mut there = Pc::new("setup-fifty");
        let layouts = |count| {
            serde_json::json!({ "theme": "light",
                "layouts": vec![serde_json::json!({ "name": "A" }); count] })
            .to_string()
        };
        assert!(there.read(&layouts(51)).unwrap_err().contains("at most 50"));
        let setup = there.read(&layouts(48)).unwrap();
        assert!(there.add(setup).unwrap_err().contains("already 50"));
        assert_eq!(there.mine, mine());
        let setup = there.read(&layouts(47)).unwrap();
        assert!(there.add(setup).is_ok());
    }
}
