//! What is allowed in Oxet's files, described once. The checks, their messages
//! and the schema for text editors all come from this description, so they
//! cannot say different things.

use std::collections::BTreeSet;
use std::fmt;

use serde_json::{Map, Value, json};
use tm_core::{
    Area, COMMAND_AREAS, ColorPart, DeviceKind, GraphSize, GroupBy, KeyAction, ListSide, Side,
    TabStyle, catalog, color_entry, one_line, own_command_id, part,
};

use crate::setup_file::Setting;

/// Larger files are not read. Oxet's own are far smaller.
pub(crate) const MAX_FILE: u64 = 1024 * 1024;
pub(crate) const WIDTHS: std::ops::RangeInclusive<f64> = 20.0..=4000.0;

pub(crate) struct Field {
    name: &'static str,
    about: &'static str,
    shape: Shape,
}

/// What a value has to look like.
pub(crate) enum Shape {
    /// Only these fields, each of which can be left out.
    Object(Vec<Field>),
    /// Such as "#e05a2b", or "default".
    Color,
    /// Any names, or only the listed ones, all with the same kind of value.
    Map(Option<Vec<&'static str>>, Box<Shape>),
    List(Box<Shape>),
    /// Parts of an area, in the order they are shown.
    Parts(Area),
    /// One column of a table.
    Column(Area),
    Choice(Vec<&'static str>),
    Text,
    Flag,
    Width,
    Version,
    /// Kept by Oxet itself. Changing it does nothing.
    Ignored,
}

/// Why a file cannot be used, in words a person or a tool can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mistake {
    pub line: Option<usize>,
    pub message: String,
}

impl Mistake {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            line: None,
            message: message.into(),
        }
    }
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "Line {line}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

/// The shape of one field of an object.
pub(crate) fn shape_of<'a>(fields: &'a [Field], name: &str) -> &'a Shape {
    let field = fields.iter().find(|field| field.name == name);
    &field.expect("only used for fields that exist").shape
}

fn field(name: &'static str, about: &'static str, shape: Shape) -> Field {
    Field { name, about, shape }
}

fn kinds() -> Vec<&'static str> {
    DeviceKind::ALL.map(DeviceKind::id).to_vec()
}

fn graph_size() -> Shape {
    Shape::Choice(GraphSize::ALL.map(GraphSize::id).to_vec())
}

fn widths(area: Area) -> Shape {
    let columns = catalog()
        .iter()
        .filter(|part| part.area == area)
        .map(|part| part.id)
        .collect();
    Shape::Map(Some(columns), Box::new(Shape::Width))
}

/// Where the parts of an area are, for the schema.
const fn about(area: Area) -> &'static str {
    match area {
        Area::Tabs => "Tabs",
        Area::Columns => "Columns of Processes",
        Area::Toolbar => "Toolbar of Processes",
        Area::Menu => "Right-click menu of Processes",
        Area::Bar => "Extras around the tabs. Their order does not matter.",
        Area::DetailsColumns => "Columns of Details",
        Area::DetailsToolbar => "Toolbar of Details",
        Area::DetailsMenu => "Right-click menu of Details",
        Area::ServicesColumns => "Columns of Services",
        Area::ServicesToolbar => "Toolbar of Services",
        Area::StartupColumns => "Columns of Startup apps",
        Area::StartupToolbar => "Toolbar of Startup apps",
        Area::UsersColumns => "Columns of Users",
        Area::UsersToolbar => "Toolbar of Users",
        Area::PerformanceToolbar => "Toolbar of Performance",
        Area::Sections(_) => "Large blocks of a device page, from top to bottom",
        Area::Graphs(_) => "Small graphs under the main one",
        Area::Numbers(_) => "Values under the graphs",
    }
}

fn parts(area: Area) -> Field {
    field(area.key(), about(area), Shape::Parts(area))
}

/// Areas that are fields of `content` itself. The others are in `pages`.
const FIRST_AREAS: [Area; 4] = [Area::Tabs, Area::Columns, Area::Toolbar, Area::Menu];

/// A file in the `layouts` folder.
pub(crate) fn layout_shape() -> Shape {
    use Shape::{Choice, Column, Flag, Ignored, List, Object, Text, Version};
    let list_of_devices = || List(Box::new(Text));
    let device_setup = Object(vec![
        field(
            "parts",
            "What this device shows. An area that is left out follows the others of its kind.",
            Object(
                Area::ALL
                    .into_iter()
                    .filter(|area| area.device_kind().is_some())
                    .map(parts)
                    // Oxet 0.3.7 and older wrote these by mistake.
                    .chain(["cpu_graphs", "ram_graphs"].map(|key| field(key, "Not used", Ignored)))
                    .collect(),
            ),
        ),
        field("graph_size", "Size of its main graph", graph_size()),
    ]);
    let performance = Object(vec![
        field(
            "list_side",
            "Where the list of devices is",
            Choice(ListSide::ALL.map(ListSide::id).to_vec()),
        ),
        field("view_all", "Show every graph at once", Flag),
        field(
            "show_all_adapters",
            "Also show virtual and disconnected adapters",
            Flag,
        ),
        field(
            "order",
            "Devices in the order they are listed, by their names in this-pc.json, such as \"Disk 0\"",
            list_of_devices(),
        ),
        field(
            "hidden",
            "Devices to hide, by their names in this-pc.json",
            list_of_devices(),
        ),
        field(
            "added",
            "Devices to show although their kind is hidden or left out",
            list_of_devices(),
        ),
        field(
            "hidden_kinds",
            "Kinds of devices to hide, including ones connected later",
            List(Box::new(Choice(kinds()))),
        ),
        field(
            "graph_size",
            "Size of the main graph, by kind of device",
            Shape::Map(Some(kinds()), Box::new(graph_size())),
        ),
        field(
            "own",
            "Setups for single devices, by their names in this-pc.json",
            Shape::Map(None, Box::new(device_setup)),
        ),
    ]);
    let pages = Object(vec![
        field(
            "parts",
            "What the other pages show",
            Object(
                Area::ALL
                    .into_iter()
                    .filter(|area| !FIRST_AREAS.contains(area))
                    .map(parts)
                    .collect(),
            ),
        ),
        field(
            "widths",
            "Column widths of Details, Services, Startup apps and Users",
            Object(
                [
                    Area::DetailsColumns,
                    Area::ServicesColumns,
                    Area::StartupColumns,
                    Area::UsersColumns,
                ]
                .map(|area| field(area.key(), about(area), widths(area)))
                .into(),
            ),
        ),
        field(
            "details_sort_column",
            "Column that sorts Details",
            Column(Area::DetailsColumns),
        ),
        field("details_sort_descending", "Largest first", Flag),
        field(
            "tab_side",
            "Side of the window the tabs are on",
            Choice(Side::ALL.map(Side::id).to_vec()),
        ),
        field(
            "tab_style",
            "What each tab shows",
            Choice(TabStyle::ALL.map(TabStyle::id).to_vec()),
        ),
        field("performance", "The Performance page", performance),
    ]);
    let mut content: Vec<Field> = FIRST_AREAS.map(parts).into();
    content.extend([
        field(
            "widths",
            "Column widths of Processes, in pixels",
            widths(Area::Columns),
        ),
        field(
            "name_auto_grow",
            "Let the Name column use the free room",
            Flag,
        ),
        field(
            "sort_column",
            "Column that sorts Processes",
            Column(Area::Columns),
        ),
        field("sort_descending", "Largest first", Flag),
        field(
            "group_by",
            "Headings of Processes. \"name\" is the alphabet, one heading per letter. \"started_by\" is a tree of which process started which, \"none\" one list.",
            Choice(GroupBy::ALL.map(GroupBy::id).to_vec()),
        ),
        field("pages", "Everything outside Processes", pages),
    ]);
    Object(vec![
        field("$schema", "This description, for text editors", Text),
        field("version", "Always 1", Version),
        field("id", "The name of the file without .json", Text),
        field("name", "Shown in Oxet, up to 30 characters", Text),
        field(
            "content",
            "What the layout shows. Leave out what should stay as it is.",
            Object(content),
        ),
        field("built_in", "Kept by Oxet", Ignored),
        field("edited", "Kept by Oxet", Ignored),
        field("revision", "Kept by Oxet", Ignored),
        field("seen", "Kept by Oxet", Ignored),
        field("original", "Kept by Oxet, for Reset layout", Ignored),
    ])
}

fn colors() -> Shape {
    Shape::Object(
        ColorPart::ALL
            .map(|part| field(part.id(), part.about(), Shape::Color))
            .into(),
    )
}

/// Fields that `settings.json` and shared files both have.
fn look_and_keys() -> [Field; 3] {
    [
        field(
            "theme",
            "Colors. \"system\" follows Windows.",
            Shape::Choice(vec!["dark", "light", "system"]),
        ),
        field(
            "colors",
            "Chosen colors of each theme, such as \"#e05a2b\". \"default\" is the usual one. What is left out stays as it is.",
            Shape::Object(vec![
                field("dark", "Colors of the dark theme", colors()),
                field("light", "Colors of the light theme", colors()),
            ]),
        ),
        field(
            "shortcuts",
            "Keys by action, such as \"ctrl+shift+p\", \"f5\" or \"delete\". \"none\" is no shortcut, \"default\" the usual one. What is left out stays as it is.",
            Shape::Map(
                Some(KeyAction::ALL.map(KeyAction::id).to_vec()),
                Box::new(Shape::Text),
            ),
        ),
    ]
}

/// `settings.json`.
pub(crate) fn settings_shape() -> Shape {
    let mut fields = vec![
        field("version", "Always 1", Shape::Version),
        field(
            "open_layout",
            "ID of the open layout: its file name without .json",
            Shape::Text,
        ),
    ];
    fields.extend(look_and_keys());
    Shape::Object(fields)
}

/// A file that was exported. `settings.json` and `commands.json` have this
/// shape too.
pub(crate) fn setup_shape() -> Shape {
    let Shape::Object(mut fields) = commands_shape() else {
        unreachable!("it is an object")
    };
    fields.extend(look_and_keys());
    let settings = Setting::ALL
        .into_iter()
        .filter(|setting| *setting != Setting::Theme)
        .map(|setting| {
            let choice = Shape::Choice(setting.values().to_vec());
            field(setting.id(), setting.title(), choice)
        });
    fields.extend([
        field("$schema", "This description, for text editors", Shape::Text),
        field("open_layout", "Not used", Shape::Ignored),
        field(
            "layouts",
            "Layouts, like files in the layouts folder",
            Shape::List(Box::new(layout_shape())),
        ),
        field(
            "settings",
            "Other settings",
            Shape::Object(settings.collect()),
        ),
    ]);
    Shape::Object(fields)
}

/// `commands.json`.
pub(crate) fn commands_shape() -> Shape {
    use Shape::{Flag, Ignored, Text};
    let command = Shape::Object(vec![
        field("id", "Made by Oxet. Leave it out for a new command.", Text),
        field("name", "Shown in the menu, up to 30 characters", Text),
        field(
            "program",
            "Full path of the program, or a name that is in PATH",
            Text,
        ),
        field(
            "options",
            "May use {pid}, {name}, {path} and {folder} of the selected process. Put quotes around ones that can contain spaces.",
            Text,
        ),
        field(
            "folder",
            "Full path of the folder to start in. Leave it out for the program's own.",
            Text,
        ),
        field("ask", "Ask before every run", Flag),
        field("admin", "Run as administrator, which always asks", Flag),
        field(
            "approved",
            "Set by Oxet when the person approves the command. Changing it does nothing.",
            Ignored,
        ),
    ]);
    Shape::Object(vec![
        field("version", "Always 1", Shape::Version),
        field("commands", "Own commands", Shape::List(Box::new(command))),
    ])
}

/// Read a file and check it. `kept` are parts Oxet does not know that were
/// there before, such as those of a newer version.
pub(crate) fn check(text: &str, shape: &Shape, kept: &BTreeSet<String>) -> Result<Value, Mistake> {
    let text = without_mark(text);
    let value: Value = serde_json::from_str(text).map_err(|error| Mistake {
        line: Some(error.line().max(1)),
        message: format!("This is not valid JSON: {}.", reason(&error)),
    })?;
    let checker = Checker { text, kept };
    checker.check(&value, shape, &mut Vec::new())?;
    Ok(value)
}

/// Some editors put an invisible mark at the start of a file.
pub(crate) fn without_mark(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// The message without the position, which is shown in front.
fn reason(error: &serde_json::Error) -> String {
    let text = error.to_string();
    match text.rfind(" at line ") {
        Some(end) => text[..end].to_string(),
        None => text,
    }
}

struct Checker<'a> {
    text: &'a str,
    kept: &'a BTreeSet<String>,
}

impl Checker<'_> {
    fn mistake(&self, path: &[String], word: Option<&str>, message: String) -> Mistake {
        Mistake {
            line: self.line_of(path, word),
            message,
        }
    }

    /// Line of a word after the names that lead to it.
    fn line_of(&self, path: &[String], word: Option<&str>) -> Option<usize> {
        let mut at = 0;
        let mut found = None;
        for name in path.iter().map(String::as_str).chain(word) {
            let quoted = Value::String(name.to_string()).to_string();
            let Some(next) = self.text[at..].find(&quoted) else {
                continue;
            };
            found = Some(at + next);
            at += next + quoted.len();
        }
        found.map(|at| self.text[..at].matches('\n').count() + 1)
    }

    fn wrong(&self, path: &[String], expected: &str) -> Mistake {
        let name = path.last().map_or("The file", String::as_str);
        let message = if path.is_empty() {
            format!("{name} has to be {expected}.")
        } else {
            format!("\"{name}\" has to be {expected}.")
        };
        self.mistake(path, None, message)
    }

    fn check(&self, value: &Value, shape: &Shape, path: &mut Vec<String>) -> Result<(), Mistake> {
        match shape {
            Shape::Ignored => Ok(()),
            Shape::Object(fields) => {
                let object = value
                    .as_object()
                    .ok_or_else(|| self.wrong(path, "an object, in { }"))?;
                let names: Vec<&str> = fields.iter().map(|field| field.name).collect();
                for (name, value) in object {
                    let Some(field) = fields.iter().find(|field| field.name == name) else {
                        let message = format!(
                            "There is no \"{}\" here.{}",
                            short(name),
                            hint(name, &names)
                        );
                        return Err(self.mistake(path, Some(name), message));
                    };
                    self.inside(name, path, |path| self.check(value, &field.shape, path))?;
                }
                Ok(())
            }
            Shape::Map(names, shape) => {
                let object = value
                    .as_object()
                    .ok_or_else(|| self.wrong(path, "an object, in { }"))?;
                for (name, value) in object {
                    if let Some(names) = names {
                        self.one_of(name, names, path)?;
                    }
                    self.inside(name, path, |path| self.check(value, shape, path))?;
                }
                Ok(())
            }
            Shape::List(shape) => {
                for value in self.list(value, path)? {
                    self.check(value, shape, path)?;
                }
                Ok(())
            }
            Shape::Parts(area) => {
                for value in self.list(value, path)? {
                    self.part(value, *area, path)?;
                }
                Ok(())
            }
            Shape::Column(area) => self.part(value, *area, path),
            Shape::Choice(choices) => match value.as_str() {
                Some(text) => self.one_of(text, choices, path),
                None => Err(self.wrong(path, &format!("one of: {}", choices.join(", ")))),
            },
            Shape::Text => match value.as_str() {
                Some(_) => Ok(()),
                None => Err(self.wrong(path, "text, in quotes")),
            },
            Shape::Color => match value.as_str().and_then(color_entry) {
                Some(_) => Ok(()),
                None => Err(self.wrong(
                    path,
                    "a color in quotes such as \"#e05a2b\", or \"default\"",
                )),
            },
            Shape::Flag => match value.as_bool() {
                Some(_) => Ok(()),
                None => Err(self.wrong(path, "true or false")),
            },
            Shape::Width => match value.as_f64() {
                Some(width) if WIDTHS.contains(&width) => Ok(()),
                _ => {
                    let (least, most) = (WIDTHS.start(), WIDTHS.end());
                    Err(self.wrong(path, &format!("a number from {least} to {most}")))
                }
            },
            Shape::Version => match value.as_u64() {
                Some(1) => Ok(()),
                _ => Err(self.wrong(
                    path,
                    "1. A file with another version is for another version of Oxet",
                )),
            },
        }
    }

    fn inside(
        &self,
        name: &str,
        path: &mut Vec<String>,
        check: impl FnOnce(&mut Vec<String>) -> Result<(), Mistake>,
    ) -> Result<(), Mistake> {
        path.push(name.to_string());
        let result = check(path);
        path.pop();
        result
    }

    fn list<'v>(&self, value: &'v Value, path: &[String]) -> Result<&'v Vec<Value>, Mistake> {
        value
            .as_array()
            .ok_or_else(|| self.wrong(path, "a list, in [ ]"))
    }

    fn one_of(&self, text: &str, choices: &[&str], path: &[String]) -> Result<(), Mistake> {
        if choices.contains(&text) {
            return Ok(());
        }
        let name = path.last().map_or("", String::as_str);
        let message = format!(
            "\"{name}\" cannot use \"{}\".{} Possible: {}.",
            short(text),
            hint(text, choices),
            choices.join(", ")
        );
        Err(self.mistake(path, Some(text), message))
    }

    fn part(&self, value: &Value, area: Area, path: &[String]) -> Result<(), Mistake> {
        let Some(id) = value.as_str() else {
            return Err(self.wrong(path, "the names of parts, in quotes"));
        };
        if part(area, id).is_some() || self.kept.contains(id) {
            return Ok(());
        }
        // Commands of another PC, or ones that still wait, are only not shown.
        if own_command_id(id).is_some() && COMMAND_AREAS.contains(&area) {
            return Ok(());
        }
        let parts = catalog().iter().filter(|part| part.area == area);
        let names: Vec<&str> = parts.clone().map(|part| part.id).collect();
        let label = parts
            .clone()
            .find(|part| part.label.eq_ignore_ascii_case(id.trim()));
        let hint = match label {
            Some(part) => format!(" Did you mean \"{}\"?", part.id),
            None => hint(id, &names),
        };
        let name = path.last().map_or("", String::as_str);
        let message = format!("\"{name}\" has no part called \"{}\".{hint}", short(id));
        Err(self.mistake(path, Some(id), message))
    }
}

/// Text from a file, safe to show.
fn short(text: &str) -> String {
    one_line(text).trim().chars().take(60).collect()
}

fn hint(text: &str, choices: &[&str]) -> String {
    nearest(text, choices)
        .map(|choice| format!(" Did you mean \"{choice}\"?"))
        .unwrap_or_default()
}

/// The choice that needs the fewest typed changes, if it is close.
fn nearest<'a>(text: &str, choices: &[&'a str]) -> Option<&'a str> {
    let text = text.trim().to_lowercase().replace([' ', '-'], "_");
    let far = (text.chars().count() / 3).clamp(1, 3);
    choices
        .iter()
        .map(|choice| (distance(&text, choice), *choice))
        .filter(|(distance, _)| *distance <= far)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, choice)| choice)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    // Longer texts are never close to one of ours.
    let a: Vec<char> = a.chars().take(64).collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, from) in a.iter().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, to) in b.iter().enumerate() {
            let changed = before + usize::from(from != to);
            before = row[j + 1];
            row[j + 1] = changed.min(before + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// `over` on top of `base`. What `over` leaves out stays as it is in `base`.
pub(crate) fn merge(base: Value, over: Value, shape: &Shape) -> Value {
    match (base, over, shape) {
        (Value::Object(mut base), Value::Object(over), Shape::Object(fields)) => {
            for (name, value) in over {
                let shape = fields.iter().find(|field| field.name == name);
                let value = match (base.remove(&name), shape) {
                    (Some(old), Some(field)) => merge(old, value, &field.shape),
                    _ => value,
                };
                base.insert(name, value);
            }
            Value::Object(base)
        }
        (_, over, _) => over,
    }
}

/// The same description for text editors and AI tools.
pub(crate) fn schema(title: &str, shape: &Shape) -> Value {
    let mut schema = describe(shape);
    schema["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    schema["title"] = json!(title);
    schema
}

fn describe(shape: &Shape) -> Value {
    match shape {
        Shape::Object(fields) => {
            let properties: Map<String, Value> = fields
                .iter()
                .map(|field| {
                    let mut value = describe(&field.shape);
                    value["description"] = json!(field.about);
                    (field.name.to_string(), value)
                })
                .collect();
            json!({ "type": "object", "properties": properties, "additionalProperties": false })
        }
        Shape::Map(names, shape) => match names {
            Some(names) => json!({
                "type": "object",
                "propertyNames": { "enum": names },
                "additionalProperties": describe(shape),
            }),
            None => json!({ "type": "object", "additionalProperties": describe(shape) }),
        },
        Shape::List(shape) => json!({ "type": "array", "items": describe(shape) }),
        Shape::Parts(area) => {
            json!({ "type": "array", "uniqueItems": true, "items": one_part(*area) })
        }
        Shape::Column(area) => one_part(*area),
        Shape::Choice(choices) => json!({ "enum": choices }),
        Shape::Text => json!({ "type": "string" }),
        Shape::Color => json!({
            "type": "string",
            "pattern": "^(#?([0-9a-fA-F]{3}|[0-9a-fA-F]{6})|default)$",
        }),
        Shape::Flag => json!({ "type": "boolean" }),
        Shape::Width => json!({
            "type": "number",
            "minimum": WIDTHS.start(),
            "maximum": WIDTHS.end(),
        }),
        Shape::Version => json!({ "const": 1 }),
        Shape::Ignored => json!({}),
    }
}

fn one_part(area: Area) -> Value {
    let mut parts: Vec<Value> = catalog()
        .iter()
        .filter(|part| part.area == area)
        .map(|part| json!({ "const": part.id, "title": part.label, "description": part.about }))
        .collect();
    if COMMAND_AREAS.contains(&area) {
        parts.push(json!({
            "type": "string",
            "pattern": "^command:",
            "description": "An own command, by its ID in commands.json",
        }));
    }
    json!({ "anyOf": parts })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(text: &str) -> Result<Value, String> {
        check(text, &layout_shape(), &BTreeSet::new()).map_err(|mistake| mistake.to_string())
    }

    #[test]
    fn a_mistake_is_named_with_its_line_and_the_nearest_right_word() {
        let cases = [
            (
                "{\n  \"version\": 1,\n  \"content\": {\n",
                "Line 4: This is not valid JSON",
            ),
            (
                "{\"content\": {\n\"columns\": [\"gpu\"],\n\"toolbar\": [\"run\", \"gpu\"]}}",
                "Line 3: \"toolbar\" has no part called \"gpu\".",
            ),
            (
                "{\"content\": {\n\"columns\": [\n\"name\",\n\"gpus\"]}}",
                "Line 4: \"columns\" has no part called \"gpus\". Did you mean \"gpu\"?",
            ),
            (
                "{\"content\": {\"columns\": [\"RAM (full)\"]}}",
                "Line 1: \"columns\" has no part called \"RAM (full)\". Did you mean \"ram_full\"?",
            ),
            (
                "{\n\"contents\": {}}",
                "Line 2: There is no \"contents\" here. Did you mean \"content\"?",
            ),
            (
                "{\"content\": {\"pages\": {\n\"tab_side\": \"buttom\"}}}",
                "Line 2: \"tab_side\" cannot use \"buttom\". Did you mean \"bottom\"? Possible: left, right, top, bottom.",
            ),
            (
                "{\"content\": {\n\"columns\": \"name\"}}",
                "Line 2: \"columns\" has to be a list, in [ ].",
            ),
            (
                "{\"content\": {\"name_auto_grow\": \"yes\"}}",
                "Line 1: \"name_auto_grow\" has to be true or false.",
            ),
            (
                "{\"content\": {\"widths\": {\"cpu\": 5}}}",
                "Line 1: \"cpu\" has to be a number from 20 to 4000.",
            ),
            (
                "{\"content\": {\"widths\": {\"cpus\": 90}}}",
                "Line 1: \"widths\" cannot use \"cpus\". Did you mean \"cpu\"?",
            ),
            ("{\"version\": 2}", "Line 1: \"version\" has to be 1."),
            ("[]", "The file has to be an object, in { }."),
            (
                "{\"name\": 5}",
                "Line 1: \"name\" has to be text, in quotes.",
            ),
        ];
        for (text, message) in cases {
            let found = layout(text).unwrap_err();
            assert!(found.starts_with(message), "{found}\nexpected {message}");
        }
    }

    #[test]
    fn a_word_far_from_every_part_gets_no_guess() {
        let found = layout("{\"content\": {\"columns\": [\"temperature\"]}}").unwrap_err();
        assert!(!found.contains("Did you mean"), "{found}");
    }

    #[test]
    fn hidden_characters_from_a_file_are_not_shown() {
        let found = layout("{\"a\\u202Eb\\nc\": 1}").unwrap_err();
        assert!(found.contains("\"ab c\""), "{found}");
    }

    #[test]
    fn parts_from_a_newer_version_and_other_commands_are_kept() {
        let text =
            "{\"content\": {\"columns\": [\"name\", \"future\"], \"menu\": [\"command:abc\"]}}";
        assert!(layout(text).unwrap_err().contains("future"));
        let kept = BTreeSet::from(["future".to_string()]);
        assert!(check(text, &layout_shape(), &kept).is_ok());
        let tab = "{\"content\": {\"tabs\": [\"command:abc\"]}}";
        assert!(layout(tab).unwrap_err().contains("command:abc"));
    }

    #[test]
    fn a_mark_at_the_start_does_not_matter() {
        assert!(layout("\u{feff}{\"name\": \"A\"}").is_ok());
    }

    #[test]
    fn what_is_left_out_stays() {
        let shape = layout_shape();
        let base = json!({ "name": "A", "content": {
            "tabs": ["processes"], "widths": { "cpu": 90, "ram": 80 },
            "pages": { "tab_side": "left", "parts": { "bar": ["logo"], "details_menu": [] } },
        }});
        let over = json!({ "content": {
            "widths": { "cpu": 100 },
            "pages": { "parts": { "bar": [] } },
        }});
        assert_eq!(
            merge(base, over, &shape),
            json!({ "name": "A", "content": {
                "tabs": ["processes"], "widths": { "cpu": 100 },
                "pages": { "tab_side": "left", "parts": { "bar": [], "details_menu": [] } },
            }})
        );
    }

    #[test]
    fn the_schema_names_every_part_and_says_what_it_does() {
        let text = schema("Oxet layout", &layout_shape()).to_string();
        for part in catalog() {
            assert!(text.contains(&format!("\"const\":\"{}\"", part.id)));
            assert!(
                text.contains(&json!(part.about).to_string()),
                "{}",
                part.about
            );
        }
    }
}
