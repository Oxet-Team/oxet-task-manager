//! `settings.json`: the theme and the open layout, for people and tools.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tm_core::LayoutSet;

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

    pub(crate) fn save(&mut self, theme: ThemeMode, set: &LayoutSet) -> std::io::Result<bool> {
        let settings = Settings {
            version: 1,
            theme: Some(theme.pref_value().to_string()),
            open_layout: Some(set.active().id.clone()),
        };
        self.file.write(serde_json::to_string_pretty(&settings)?)
    }

    /// What someone else changed, if it can be used. `None` for nothing.
    pub(crate) fn outside(&mut self, set: &LayoutSet) -> Option<Result<Settings, Mistake>> {
        let text = match self.file.look() {
            Look::Changed(text) => text,
            Look::Unusable(mistake) => return Some(Err(mistake)),
            Look::Same | Look::Gone | Look::Busy => return None,
        };
        let result = read(&text, set);
        match &result {
            Ok(_) => self.file.accept(text),
            Err(_) => self.file.refuse(text),
        }
        Some(result)
    }
}

fn read(text: &str, set: &LayoutSet) -> Result<Settings, Mistake> {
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
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_store::tests::Folder;

    #[test]
    fn the_theme_and_the_open_layout_can_be_changed_from_outside() {
        let folder = Folder::new("shared-settings");
        let path = folder.0.join("settings.json");
        let mut store = SettingsStore::new(path.clone());
        store.file.shared = true;
        let set = LayoutSet::built_ins();
        assert_eq!(store.load(None), Settings::default());
        assert!(store.save(ThemeMode::Dark, &set).unwrap());
        assert_eq!(store.outside(&set), None);

        std::fs::write(&path, r#"{ "theme": "light" }"#).unwrap();
        assert!(
            !store.save(ThemeMode::Dark, &set).unwrap(),
            "looked at first"
        );
        let settings = store.outside(&set).unwrap().unwrap();
        assert_eq!(settings.theme.as_deref(), Some("light"));
        assert_eq!(settings.open_layout, None);
        assert!(store.save(ThemeMode::Light, &set).unwrap());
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
            let mistake = store.outside(&set).unwrap().unwrap_err();
            assert!(mistake.message.contains(reason), "{mistake}");
            assert_eq!(store.outside(&set), None, "named once");
        }
        // The text with the mistake is kept, and the file works again.
        assert!(store.save(ThemeMode::Dark, &set).unwrap());
        assert!(folder.0.join("settings.json.damaged").is_file());
        assert_eq!(store.outside(&set), None);
    }
}
