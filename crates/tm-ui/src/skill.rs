//! The skill: a short text that teaches AI tools how Oxet's files work. Oxet
//! writes it from its own description of the files, so it always fits.

use std::io;
use std::path::{Path, PathBuf};

use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div};
use serde_json::Value;
use tm_core::{Area, ColorPart, GroupBy, KeyAction, catalog};

use crate::format::{layout_shape, schema};
use crate::layout_store::write_safely;
use crate::outside::folder;
use crate::{SpikeApp, flat_action_button, settings_row};

/// In every skill Oxet wrote. Without it, a folder belongs to someone else.
const MARK: &str = "<!-- Written by Oxet Task Manager. It is replaced with each version. -->";
const SKILL: &str = "SKILL.md";
const SCHEMA: &str = "layout.schema.json";

/// A folder where tools look for skills.
pub(crate) struct Place {
    id: &'static str,
    title: &'static str,
    folder: &'static str,
}

pub(crate) const PLACES: [Place; 2] = [
    Place {
        id: "skill-shared",
        title: "Skill for OpenCode, DeepSeek Harness and other tools",
        folder: r".agents\skills\oxet",
    },
    Place {
        id: "skill-claude",
        title: "Skill for Claude Code",
        folder: r".claude\skills\oxet",
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Missing,
    Ours,
    /// Another skill with this name, which is left alone.
    Theirs,
}

fn state(folder: &Path) -> State {
    match std::fs::read_to_string(folder.join(SKILL)) {
        Ok(text) if text.contains(MARK) => State::Ours,
        Ok(_) => State::Theirs,
        Err(_) if folder.exists() => State::Theirs,
        Err(_) => State::Missing,
    }
}

fn add(folder: &Path) -> io::Result<()> {
    if state(folder) == State::Theirs {
        return Err(io::Error::other("another skill has this name"));
    }
    std::fs::create_dir_all(folder)?;
    let schema = schema("Oxet layout", &layout_shape());
    write_safely(&folder.join(SCHEMA), lines(&schema, 0))?;
    write_safely(&folder.join(SKILL), text())
}

/// Remove only what Oxet wrote. The folder goes too if nothing else is in it.
fn remove(folder: &Path) -> io::Result<()> {
    if state(folder) != State::Ours {
        return Ok(());
    }
    std::fs::remove_file(folder.join(SCHEMA)).or_else(|error| match error.kind() {
        io::ErrorKind::NotFound => Ok(()),
        _ => Err(error),
    })?;
    std::fs::remove_file(folder.join(SKILL))?;
    let _ = std::fs::remove_dir(folder);
    Ok(())
}

/// JSON with each part on one line, so that a search shows all of it and the
/// file stays small.
fn lines(value: &Value, depth: usize) -> String {
    let inner = "  ".repeat(depth + 1);
    let list = |open: char, close: char, items: Vec<String>| {
        format!(
            "{open}\n{}\n{}{close}",
            items.join(",\n"),
            "  ".repeat(depth)
        )
    };
    let deep = |value: &Value| value.is_object() || value.is_array();
    match value {
        Value::Object(fields) if fields.values().any(deep) => {
            let item = |(name, value): (&String, &Value)| {
                let name = Value::String(name.clone());
                format!("{inner}{name}: {}", lines(value, depth + 1))
            };
            list('{', '}', fields.iter().map(item).collect())
        }
        Value::Array(items) if items.iter().any(deep) => {
            let item = |value| format!("{inner}{}", lines(value, depth + 1));
            list('[', ']', items.iter().map(item).collect())
        }
        _ => value.to_string(),
    }
}

/// Bring a skill from an earlier version up to date.
fn renew(folder: &Path) {
    let old = |file: &str, new: &str| {
        std::fs::read_to_string(folder.join(file)).is_ok_and(|text| text != new)
    };
    if state(folder) == State::Ours && old(SKILL, &text()) {
        let _ = add(folder);
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

pub(crate) fn renew_all() {
    if let Some(home) = home() {
        for place in PLACES {
            renew(&home.join(place.folder));
        }
    }
}

fn parts(area: Area) -> String {
    let names: Vec<String> = catalog()
        .iter()
        .filter(|part| part.area == area)
        .map(|part| format!("`{}`", part.id))
        .collect();
    names.join(", ")
}

/// Examples in the skill. A test puts each through the checks.
const NEW_LAYOUT: &str = r#"{
  "version": 1,
  "name": "Gaming small",
  "content": {
    "tabs": ["processes", "performance"],
    "columns": ["name", "cpu", "gpu", "ram"],
    "toolbar": ["search", "end"],
    "sort_column": "gpu",
    "sort_descending": true,
    "pages": { "tab_side": "bottom", "tab_style": "icons" }
  }
}"#;
const DEVICES: &str = r#"{
  "content": {
    "pages": {
      "performance": {
        "hidden_kinds": ["network"],
        "order": ["GPU 0", "CPU", "RAM"],
        "graph_size": { "gpu": "large" }
      }
    }
  }
}"#;
const SETTINGS: &str = r##"{
  "theme": "light",
  "colors": { "light": { "accent": "#c2410c", "window": "#faf6f0" } },
  "open_layout": "gaming-small",
  "shortcuts": { "pause": "f5", "end_task": "none" }
}"##;
const COMMAND: &str = r#"{
  "version": 1,
  "commands": [
    {
      "name": "Open its folder",
      "program": "C:\\Windows\\explorer.exe",
      "options": "\"{folder}\""
    }
  ]
}"#;

/// Every action with its usual keys.
fn shortcut_list() -> String {
    KeyAction::ALL
        .map(|action| {
            let keys = action
                .default()
                .map_or_else(|| "none".to_string(), |keys| format!("`{}`", keys.id()));
            format!("- `{}`, {}: {keys}", action.id(), action.label())
        })
        .join("\n")
}

fn color_list() -> String {
    ColorPart::ALL
        .map(|part| format!("- `{}`, {}: {}", part.id(), part.label(), part.about()))
        .join("\n")
}

fn text() -> String {
    format!(
        r#"---
name: oxet
description: Customize Oxet Task Manager on this Windows PC by editing its JSON files. Use it when someone wants to change how Oxet looks, such as its layouts, tabs, columns, toolbars, menus, Performance page, theme, colors or keyboard shortcuts, or wants a command of their own in its menus.
---

{MARK}

# Customize Oxet Task Manager

Oxet keeps everything it shows in JSON files. Change a file, and the open Oxet shows it within a second. The person sees a notice with **Undo**.

All files are in this folder. Use the full path, in quotes when you use a shell:

`{folder}`

| File | What for |
|---|---|
| `layouts\<name>.json` | One layout each. A new file is a new layout. |
| `settings.json` | Theme, colors, open layout and keyboard shortcuts |
| `commands.json` | The person's own commands |
| `last-change.json` | Written by Oxet: how your last change went |
| `this-pc.json` | Written by Oxet: names for the disks, adapters and GPUs, such as `Disk 0` |

## Steps

1. Read the layout file right before you change it. The file name is the layout's ID, such as `full.json`, `simple.json` or `gaming.json`. For a new one, use small letters a to z, numbers and `-`.
2. Change only what was asked for, and write the file as UTF-8.
3. Wait two seconds, then read `last-change.json`.
   - `"ok": true`: done.
   - `"ok": false`: nothing from that file was used. `mistakes` says what is wrong and in which line. Correct it and try again.
   - Its `time` did not change: Oxet is closed, or the person is busy in it. Your change shows up later. If it still does not, ask the person to turn on **Settings > Files and AI tools > Load changes made outside Oxet**.
4. Tell the person what you changed, and that they can undo it in Oxet.

Oxet may write the file again in its full form. That is not a mistake.

## Layouts

You can leave out everything that should stay as it is. In a new layout, what is left out is as in Full. Lists are in the order they are shown, and only parts in a list are shown. A new layout with a few columns:

```json
{NEW_LAYOUT}
```

The names used most:

- `tabs`: {tabs}
- `columns` of Processes: {columns}
- `toolbar` of Processes: {toolbar}
- `menu` of Processes: {menu}
- `group_by`, the headings of Processes: {groups}

Everything else, such as Details, Services and the graphs and numbers of Performance, is in `content.pages`. **Look up the names in `layout.schema.json`, next to this file.** It lists every field and every part, with what it does. Search in it for a word such as "temperature" before you say that Oxet cannot show something.

Performance, with devices named as in `this-pc.json`:

```json
{DEVICES}
```

Oxet always keeps one tab, one device, and a column that names each row.

## Theme, colors, open layout and shortcuts

`settings.json`. Leave out what should stay. The theme is `dark`, `light` or `system`:

```json
{SETTINGS}
```

`colors` changes single colors of the `dark` and the `light` theme, which are apart. Write them as `#rrggbb`; `default` brings the usual one back. The colors:

{colors}

- Change as few as you can. Start with `window` and `accent`: tabs, tables, menus, lines and buttons follow them, and texts turn dark on a bright window.
- Texts need a contrast of 4.5 to what is behind them, and graphs 3. Oxet also takes colors that are hard to read, and then warns the person in **Settings > Colors**.
- With the theme `system`, change both themes.

`shortcuts` gives an action keys such as `ctrl+shift+p`, `alt+n`, `f5` or `delete`. `none` takes its shortcut away, and `default` brings the usual one back. The file only has the changed ones. The actions, with their usual keys:

{shortcuts}

- Outside Performance, a letter needs `ctrl` or `alt`. Never use both together.
- Two actions of the same page cannot have the same keys. To move keys, also give the other action new ones or `none`.

## Commands

Add an entry to `commands` in `commands.json`, without an `id`. Keep the other entries as they are.

```json
{COMMAND}
```

- `options` can use `{{pid}}`, `{{name}}`, `{{path}}` and `{{folder}}` of the selected process. Put quotes around ones that can contain spaces. Batch files and shells can only use `{{pid}}`.
- `"ask": true` asks before every run. `"admin": true` runs it as administrator, which always asks.
- **A command does nothing until the person has looked at it in Oxet and approved it.** Tell them so. Changing an approved command makes it wait again.

## Do not

- Do not change `last-saved.json`, `ui-state.json`, or the fields `built_in`, `edited`, `revision`, `seen`, `original` and `approved`. Oxet keeps them.
- Do not delete layout files to remove a layout. Oxet writes them back. The person can delete layouts in Oxet.
- These files cannot end processes, control services or show what is running.
"#,
        folder = folder().display(),
        tabs = parts(Area::Tabs),
        columns = parts(Area::Columns),
        toolbar = parts(Area::Toolbar),
        menu = parts(Area::Menu),
        shortcuts = shortcut_list(),
        colors = color_list(),
        groups = GroupBy::ALL.map(|by| format!("`{}`", by.id())).join(", "),
    )
}

impl SpikeApp {
    fn change_skill(&mut self, folder: &Path, adding: bool, cx: &mut Context<Self>) {
        let result = if adding { add(folder) } else { remove(folder) };
        let message = match (&result, adding) {
            (Ok(()), true) => "Skill added. Start your AI tool again.".to_string(),
            (Ok(()), false) => "Skill removed.".to_string(),
            (Err(error), _) => format!("That did not work: {error}"),
        };
        self.show_notice(result.is_ok(), &message, cx);
    }
}

/// A row for each place, while changes are loaded or a skill is still there.
pub(crate) fn skill_rows(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let Some(home) = home() else {
        return Vec::new();
    };
    PLACES
        .into_iter()
        .filter_map(|place| {
            let folder = home.join(place.folder);
            let state = state(&folder);
            if !app.load_outside && state != State::Ours {
                return None;
            }
            let about = match state {
                State::Theirs => format!(
                    "There is another skill in {}, which Oxet leaves alone.",
                    folder.display()
                ),
                _ => format!(
                    "Teaches the tool how Oxet's files work. Goes in {}.",
                    folder.display()
                ),
            };
            let adding = state == State::Missing;
            let control = div().flex_shrink_0().child(flat_action_button(
                place.id,
                if state == State::Ours {
                    "Remove"
                } else {
                    "Add"
                },
                state != State::Theirs,
                cx.listener(move |this, _, _, cx| this.change_skill(&folder, adding, cx)),
            ));
            Some(settings_row(
                place.title,
                &about,
                control.into_any_element(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_store::tests::Folder;
    use crate::format::{Shape, check, commands_shape, settings_shape};
    use std::collections::BTreeSet;

    #[test]
    fn every_example_in_the_skill_works() {
        let examples: [(&str, Shape); 4] = [
            (NEW_LAYOUT, layout_shape()),
            (DEVICES, layout_shape()),
            (SETTINGS, settings_shape()),
            (COMMAND, commands_shape()),
        ];
        let skill = text();
        assert_eq!(skill.matches("```json").count(), examples.len());
        for (example, shape) in examples {
            check(example, &shape, &BTreeSet::new()).unwrap();
            assert!(skill.contains(example));
        }
    }

    #[test]
    fn the_skill_has_what_tools_need_to_find_it() {
        let skill = text();
        assert!(skill.starts_with("---\nname: oxet\ndescription: "));
        let description = skill.lines().nth(2).unwrap();
        assert!(description.len() < 1024, "the longest that is allowed");
        assert!(skill.contains("`ram_full`") && skill.contains("`started_by`"));
        assert!(skill.contains("{pid}"));
        assert!(!skill.contains("{{"));
    }

    /// File tools do not fill in `%LOCALAPPDATA%`, so the tool would guess.
    #[test]
    fn the_skill_says_where_the_files_really_are() {
        let folder = folder();
        assert!(folder.is_absolute());
        assert!(text().contains(&format!("`{}`", folder.display())));
        assert!(!text().contains("LOCALAPPDATA"));
    }

    #[test]
    fn only_a_skill_from_oxet_is_changed_or_removed() {
        let folder = Folder::new("skill");
        let place = folder.0.join(r"skills\oxet");
        assert_eq!(state(&place), State::Missing);
        add(&place).unwrap();
        assert_eq!(state(&place), State::Ours);
        let schema = std::fs::read_to_string(place.join(SCHEMA)).unwrap();
        assert!(serde_json::from_str::<serde_json::Value>(&schema).is_ok());

        // From an earlier version.
        std::fs::write(place.join(SKILL), format!("old {MARK}")).unwrap();
        renew(&place);
        assert_eq!(std::fs::read_to_string(place.join(SKILL)).unwrap(), text());
        // Something of the person's own in the folder stays.
        std::fs::write(place.join("notes.md"), "mine").unwrap();
        remove(&place).unwrap();
        assert!(place.join("notes.md").is_file() && !place.join(SKILL).exists());

        std::fs::write(place.join(SKILL), "someone else's").unwrap();
        assert_eq!(state(&place), State::Theirs);
        assert!(add(&place).is_err());
        remove(&place).unwrap();
        renew(&place);
        assert_eq!(
            std::fs::read_to_string(place.join(SKILL)).unwrap(),
            "someone else's"
        );
    }

    #[test]
    fn the_schema_has_one_line_for_each_part() {
        let value = schema("Oxet layout", &layout_shape());
        let text = lines(&value, 0);
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), value);
        let line = text
            .lines()
            .find(|line| line.contains("\"ram_full\""))
            .unwrap();
        assert!(
            line.contains("RAM (full)") && line.contains("memory"),
            "{line}"
        );
        assert!(text.len() < 70_000, "{}", text.len());
    }

    #[test]
    fn nothing_is_added_by_itself() {
        let folder = Folder::new("skill-none");
        let place = folder.0.join("oxet");
        renew(&place);
        assert!(!place.exists());
    }
}
