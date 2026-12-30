//! `settings.json`: the theme, the open layout and the changed colors and
//! shortcuts, for people and tools.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tm_core::{ColorEntries, Colors, LayoutSet, Shortcuts};

use crate::ThemeMode;
use crate::format::{Mistake, check, settings_shape, without_mark};
use crate::shared_file::{Look, SharedFile};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub(crate) struct Settings {
    #[serde(default)]
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_layout: Option<String>,
    /// By theme, then by part. Only the changed ones when Oxet writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<ColorEntries>,
    /// Keys by action. Only the changed ones when Oxet writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcuts: Option<BTreeMap<String, String>>,
}

/// What the person chose in Oxet, besides the open layout.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chosen {
    pub theme: ThemeMode,
    pub colors: Colors,
    pub shortcuts: Shortcuts,
}

pub(crate) struct SettingsStore {
    pub file: SharedFile,
}

impl SettingsStore {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            file: SharedFile::new(path),
        }
    }

    /// At the start, without checks. A file that cannot be read counts as
    /// missing and is not lost, because the next save moves it aside.
    ///
    /// `kept` is what the file said when Oxet last saved it, if that is known.
    pub(crate) fn load(&mut self, kept: Option<Option<String>>) -> Settings {
        let text = match kept {
            Some(Some(text)) => text,
            Some(None) => return Settings::default(),
            None => match self.file.look() {
                Look::Changed(text) => text,
                _ => return Settings::default(),
            },
        };
        match serde_json::from_str::<Settings>(without_mark(&text)) {
            Ok(settings) => {
                self.file.accept(text);
                settings
            }
            Err(_) => {
                self.file.refuse(text);
                Settings::default()
            }
        }
    }

    pub(crate) fn save(&mut self, chosen: &Chosen, set: &LayoutSet) -> std::io::Result<bool> {
        let settings = Settings {
            version: 1,
            theme: Some(chosen.theme.pref_value().to_string()),
            open_layout: Some(set.active().id.clone()),
            colors: Some(chosen.colors.entries()).filter(|colors| !colors.is_empty()),
            shortcuts: chosen
                .shortcuts
                .any_changed()
                .then(|| chosen.shortcuts.entries()),
        };
        self.file.write(serde_json::to_string_pretty(&settings)?)
    }

    /// What someone else changed, if it can be used. `None` for nothing.
    pub(crate) fn outside(
        &mut self,
        set: &LayoutSet,
        now: &Chosen,
    ) -> Option<Result<Found, Mistake>> {
        let text = match self.file.look() {
            Look::Changed(text) => text,
            Look::Unusable(mistake) => return Some(Err(mistake)),
            Look::Same | Look::Gone | Look::Busy => return None,
        };
        let result = read(&text, set, now);
        match &result {
            Ok(_) => self.file.accept(text),
            Err(_) => self.file.refuse(text),
        }
        Some(result)
    }
}

/// What the file asks for, on top of what Oxet has now.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Found {
    pub chosen: Chosen,
    pub open_layout: Option<String>,
}

fn read(text: &str, set: &LayoutSet, now: &Chosen) -> Result<Found, Mistake> {
    let value = check(text, &settings_shape(), &BTreeSet::new())?;
    let settings: Settings =
        serde_json::from_value(value).map_err(|error| Mistake::new(error.to_string()))?;
    if let Some(open) = &settings.open_layout
        && !set.layouts().iter().any(|layout| layout.id == *open)
    {
        let known: Vec<&str> = set
            .layouts()
            .iter()
            .map(|layout| layout.id.as_str())
            .collect();
        let open: String = tm_core::one_line(open).chars().take(60).collect();
        return Err(Mistake::new(format!(
            "There is no layout file \"{open}\". There are: {}.",
            known.join(", ")
        )));
    }
    let shortcuts = now
        .shortcuts
        .with(&settings.shortcuts.unwrap_or_default())
        .map_err(|mistake| Mistake {
            line: line_of(text, &mistake.action),
            message: mistake.message,
        })?;
    Ok(Found {
        chosen: Chosen {
            theme: settings
                .theme
                .map_or(now.theme, |theme| ThemeMode::from_pref(&theme)),
            colors: now.colors.with(&settings.colors.unwrap_or_default()),
            shortcuts,
        },
        open_layout: settings.open_layout,
    })
}

/// The line of a shortcut in the file.
pub(crate) fn line_of(text: &str, action: &str) -> Option<usize> {
    let start = text.find("\"shortcuts\"")?;
    let at = start + text[start..].find(&format!("\"{action}\""))?;
    Some(text[..at].matches('\n').count() + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_store::tests::Folder;
    use tm_core::ColorPart;

    fn chosen(theme: ThemeMode) -> Chosen {
        Chosen {
            theme,
            colors: Colors::default(),
            shortcuts: Shortcuts::default(),
        }
    }

    #[test]
    fn shortcuts_can_be_changed_from_outside() {
        let folder = Folder::new("shared-shortcuts");
        let path = folder.0.join("settings.json");
        let mut store = SettingsStore::new(path.clone());
        store.file.shared = true;
        let set = LayoutSet::built_ins();
        let mut now = chosen(ThemeMode::Dark);
        assert!(store.save(&now, &set).unwrap());
        // The usual ones are not in the file, so a later version can add some.
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("shortcuts")
        );

        std::fs::write(
            &path,
            r#"{ "shortcuts": { "pause": "F5", "search": "none" } }"#,
        )
        .unwrap();
        now = store.outside(&set, &now).unwrap().unwrap().chosen;
        assert_eq!(now.theme, ThemeMode::Dark);
        assert!(store.save(&now, &set).unwrap());
        let kept = SettingsStore::new(path.clone()).load(None);
        assert_eq!(kept.shortcuts, Some(now.shortcuts.entries()));
        assert_eq!(now.shortcuts.entries()["pause"], "f5");
        assert_eq!(now.shortcuts.entries()["search"], "none");

        for (text, line, reason) in [
            (
                "{ \"shortcuts\": {\n \"end_task\": \"x\" } }",
                2,
                "Hold Ctrl or Alt too",
            ),
            (
                "{\n \"shortcuts\": {\n \"end_task\": \"f5\" } }",
                3,
                "\"pause\" uses f5 too",
            ),
            (
                "{\n \"shortcuts\": { \"serch\": \"f6\" } }",
                2,
                "Did you mean \"search\"?",
            ),
        ] {
            std::fs::write(&path, text).unwrap();
            let mistake = store.outside(&set, &now).unwrap().unwrap_err();
            assert!(mistake.message.contains(reason), "{mistake}");
            assert_eq!(mistake.line, Some(line), "{mistake}");
        }
    }

    #[test]
    fn colors_can_be_changed_from_outside() {
        let folder = Folder::new("shared-colors");
        let path = folder.0.join("settings.json");
        let mut store = SettingsStore::new(path.clone());
        store.file.shared = true;
        let set = LayoutSet::built_ins();
        let mut now = chosen(ThemeMode::Dark);
        assert!(store.save(&now, &set).unwrap());
        assert!(!std::fs::read_to_string(&path).unwrap().contains("colors"));

        std::fs::write(
            &path,
            r##"{ "colors": { "dark": { "accent": "#E05A2B", "cpu": "#fff" } } }"##,
        )
        .unwrap();
        now = store.outside(&set, &now).unwrap().unwrap().chosen;
        assert_eq!(now.colors.get(false, ColorPart::Accent), Some(0xe05a2b));
        assert_eq!(now.colors.get(true, ColorPart::Accent), None);
        assert!(store.save(&now, &set).unwrap());
        let kept = SettingsStore::new(path.clone()).load(None);
        assert_eq!(kept.colors, Some(now.colors.entries()));

        std::fs::write(&path, r#"{ "colors": { "dark": { "cpu": "default" } } }"#).unwrap();
        now = store.outside(&set, &now).unwrap().unwrap().chosen;
        assert_eq!(now.colors.get(false, ColorPart::Accent), Some(0xe05a2b));
        assert_eq!(now.colors.get(false, ColorPart::Cpu), None);

        for (text, line, reason) in [
            (
                "{ \"colors\": { \"dark\": {\n \"accent\": \"red\" } } }",
                2,
                "such as \"#e05a2b\"",
            ),
            (
                "{ \"colors\": { \"dark\": {\n\n \"acent\": \"#e05a2b\" } } }",
                3,
                "Did you mean \"accent\"?",
            ),
            (
                "{ \"colors\": {\n \"accent\": \"#e05a2b\" } }",
                2,
                "no \"accent\"",
            ),
        ] {
            std::fs::write(&path, text).unwrap();
            let mistake = store.outside(&set, &now).unwrap().unwrap_err();
            assert!(mistake.message.contains(reason), "{mistake}");
            assert_eq!(mistake.line, Some(line), "{mistake}");
        }
    }

    #[test]
    fn the_theme_and_the_open_layout_can_be_changed_from_outside() {
        let folder = Folder::new("shared-settings");
        let path = folder.0.join("settings.json");
        let mut store = SettingsStore::new(path.clone());
        store.file.shared = true;
        let set = LayoutSet::built_ins();
        let dark = chosen(ThemeMode::Dark);
        let light = chosen(ThemeMode::Light);
        assert_eq!(store.load(None), Settings::default());
        assert!(store.save(&dark, &set).unwrap());
        assert_eq!(store.outside(&set, &dark), None);

        std::fs::write(&path, r#"{ "theme": "light" }"#).unwrap();
        assert!(!store.save(&dark, &set).unwrap(), "looked at first");
        let found = store.outside(&set, &dark).unwrap().unwrap();
        assert_eq!(found.chosen, light);
        assert_eq!(found.open_layout, None);
        assert!(store.save(&light, &set).unwrap());
        assert_eq!(
            SettingsStore::new(path.clone()).load(None).theme.as_deref(),
            Some("light")
        );

        for (text, reason) in [
            (r#"{ "theme": "blue" }"#, "Possible: dark, light, system"),
            (
                r#"{ "open_layout": "games" }"#,
                "There are: full, simple, gaming",
            ),
            (r#"{ "refresh": 1 }"#, "There is no \"refresh\" here"),
            ("", "not valid JSON"),
        ] {
            std::fs::write(&path, text).unwrap();
            let mistake = store.outside(&set, &dark).unwrap().unwrap_err();
            assert!(mistake.message.contains(reason), "{mistake}");
            assert_eq!(store.outside(&set, &dark), None, "named once");
        }
        // The text with the mistake is kept, and the file works again.
        assert!(store.save(&dark, &set).unwrap());
        assert!(folder.0.join("settings.json.damaged").is_file());
        assert_eq!(store.outside(&set, &dark), None);
    }
}
