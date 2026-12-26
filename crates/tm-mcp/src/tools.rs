//! The tools an AI tool sees, and reading what it asks for.
//!
//! The open Oxet reads the arguments itself, so nothing depends on the other
//! side having checked them.

use serde_json::{Map, Value, json};
use tm_core::{Area, DeviceKind, Edit, GraphSize, ListSide, MAX_EDITS, Side, TabStyle};

/// What a tool asks for, once every value in it makes sense.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Parts,
    Layouts,
    Change {
        layout: Option<String>,
        edits: Vec<Edit>,
    },
    Create {
        name: String,
        copy_of: Option<String>,
        edits: Vec<Edit>,
    },
    Rename {
        layout: String,
        name: String,
    },
    Switch {
        layout: String,
    },
    SetTheme(String),
    SuggestCommand(SuggestedCommand),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedCommand {
    pub name: String,
    pub program: String,
    pub options: String,
    pub start_folder: String,
    pub ask: bool,
    pub admin: bool,
    /// ID of the command it would change.
    pub replaces: Option<String>,
}

pub const THEMES: [&str; 3] = ["dark", "light", "system"];

const EDIT_KINDS: [&str; 16] = [
    "hide",
    "show",
    "move",
    "width",
    "sort",
    "tabs",
    "device_list",
    "graph_size",
    "hide_device",
    "show_device",
    "move_device",
    "hide_kind",
    "show_kind",
    "view_all",
    "all_adapters",
    "use_shared_setup",
];

const EDITS_ABOUT: &str = "Changes, made in order. If one is impossible, none is made. \
Each has \"do\" and the fields that go with it: \
hide {area, part, device?}; show {area, part, position?, device?}; move {area, part, position, device?}; \
width {area, part, width}; sort {area, part, descending?}; tabs {side?, style?}; device_list {side}; \
graph_size {kind, size, device?}; hide_device, show_device, use_shared_setup {device}; move_device {device, position}; \
hide_kind, show_kind {kind}; view_all, all_adapters {on}. \
Positions count from 0 among the shown parts. With a device, the change is for that device only.";

fn areas() -> Vec<&'static str> {
    Area::ALL.into_iter().map(Area::key).collect()
}

fn kinds() -> Vec<&'static str> {
    DeviceKind::ALL.into_iter().map(DeviceKind::id).collect()
}

fn edits_schema() -> Value {
    let list_sides: Vec<&str> = ListSide::ALL.into_iter().map(ListSide::id).collect();
    json!({
        "type": "array",
        "maxItems": MAX_EDITS,
        "description": EDITS_ABOUT,
        "items": {
            "type": "object",
            "properties": {
                "do": { "type": "string", "enum": EDIT_KINDS },
                "area": { "type": "string", "enum": areas() },
                "part": { "type": "string", "description": "A part ID from get_parts." },
                "position": { "type": "integer", "minimum": 0 },
                "device": { "type": "string", "description": "A device from get_parts, such as \"Disk 0\"." },
                "width": { "type": "number", "minimum": 30, "maximum": 1400 },
                "descending": { "type": "boolean" },
                "side": { "type": "string", "enum": list_sides },
                "style": { "type": "string", "enum": TabStyle::ALL.map(TabStyle::id) },
                "kind": { "type": "string", "enum": kinds() },
                "size": { "type": "string", "enum": GraphSize::ALL.map(GraphSize::id) },
                "on": { "type": "boolean" }
            },
            "required": ["do"],
            "additionalProperties": false
        }
    })
}

fn tool(
    name: &str,
    title: &str,
    about: &str,
    reads: bool,
    fields: Value,
    needed: &[&str],
) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": about,
        "inputSchema": {
            "type": "object",
            "properties": fields,
            "required": needed,
            "additionalProperties": false
        },
        "annotations": {
            "readOnlyHint": reads,
            "destructiveHint": false,
            "openWorldHint": false
        }
    })
}

/// Every tool, always the same and in the same order.
pub fn list() -> Value {
    let layout = json!({ "type": "string", "description": "Name of the layout." });
    json!([
        tool(
            "get_parts",
            "List the parts of Oxet",
            "Every part a layout can show, hide or move, by area, with a short description. Also the devices of this PC under neutral names, and the person's own commands. Call this before changing a layout.",
            true,
            json!({}),
            &[],
        ),
        tool(
            "read_layouts",
            "Read the layouts",
            "Every layout with what it shows, in order, which one is open, and the theme.",
            true,
            json!({}),
            &[],
        ),
        tool(
            "change_layout",
            "Change a layout",
            "Change what a layout shows. The person sees it at once and can undo it. Without a layout, the open one is changed.",
            false,
            json!({ "layout": layout, "edits": edits_schema() }),
            &["edits"],
        ),
        tool(
            "create_layout",
            "Create a layout",
            "Make a new layout from a copy of another one, or of the open one. It is not opened; use switch_layout for that.",
            false,
            json!({
                "name": { "type": "string", "maxLength": 30 },
                "copy_of": layout,
                "edits": edits_schema()
            }),
            &["name"],
        ),
        tool(
            "rename_layout",
            "Rename a layout",
            "Give a layout another name.",
            false,
            json!({ "layout": layout, "name": { "type": "string", "maxLength": 30 } }),
            &["layout", "name"],
        ),
        tool(
            "switch_layout",
            "Open a layout",
            "Make a layout the open one.",
            false,
            json!({ "layout": layout }),
            &["layout"],
        ),
        tool(
            "set_theme",
            "Set the theme",
            "Use the dark or light theme, or follow Windows.",
            false,
            json!({ "theme": { "type": "string", "enum": THEMES } }),
            &["theme"],
        ),
        tool(
            "suggest_command",
            "Suggest a command",
            "Suggest an item for Oxet's process menu that starts a program. It does nothing until the person has seen it in full and approved it, and you are not told when that happens. {pid}, {name}, {path} and {folder} in the options are filled in from the process it is used on; shells and batch files can only use {pid}.",
            false,
            json!({
                "name": { "type": "string", "maxLength": 30 },
                "program": { "type": "string", "description": "Full path, or a name that is in PATH." },
                "options": { "type": "string" },
                "start_folder": { "type": "string", "description": "Full path. Without it, the program's own folder." },
                "ask": { "type": "boolean", "description": "Ask before every run." },
                "admin": { "type": "boolean", "description": "Run as administrator, which always asks." },
                "replaces": { "type": "string", "description": "ID of a command from get_parts that this would change." }
            }),
            &["name", "program"],
        ),
    ])
}

pub fn exists(name: &str) -> bool {
    list()
        .as_array()
        .is_some_and(|tools| tools.iter().any(|tool| tool["name"] == name))
}

/// The fields of one object, each of which has to be used.
struct Fields<'a> {
    place: String,
    values: &'a Map<String, Value>,
    used: Vec<&'static str>,
}

impl<'a> Fields<'a> {
    fn new(place: String, value: &'a Value) -> Result<Self, String> {
        let values = value
            .as_object()
            .ok_or_else(|| format!("{place} has to be an object."))?;
        Ok(Self {
            place,
            values,
            used: Vec::new(),
        })
    }

    fn get(&mut self, name: &'static str) -> Option<&'a Value> {
        self.used.push(name);
        self.values.get(name).filter(|value| !value.is_null())
    }

    fn wrong(&self, name: &str, needs: &str) -> String {
        format!("{}.{name} has to be {needs}.", self.place)
    }

    fn text(&mut self, name: &'static str) -> Result<Option<String>, String> {
        match self.get(name) {
            None => Ok(None),
            Some(value) => match value.as_str() {
                Some(text) => Ok(Some(text.to_string())),
                None => Err(self.wrong(name, "text")),
            },
        }
    }

    fn need_text(&mut self, name: &'static str) -> Result<String, String> {
        self.text(name)?
            .ok_or_else(|| format!("{}.{name} is missing.", self.place))
    }

    fn flag(&mut self, name: &'static str) -> Result<Option<bool>, String> {
        match self.get(name) {
            None => Ok(None),
            Some(value) => match value.as_bool() {
                Some(flag) => Ok(Some(flag)),
                None => Err(self.wrong(name, "true or false")),
            },
        }
    }

    fn position(&mut self) -> Result<Option<usize>, String> {
        match self.get("position") {
            None => Ok(None),
            Some(value) => match value.as_u64() {
                Some(position) => Ok(Some(usize::try_from(position).unwrap_or(usize::MAX))),
                None => Err(self.wrong("position", "a whole number from 0")),
            },
        }
    }

    fn need_position(&mut self) -> Result<usize, String> {
        self.position()?
            .ok_or_else(|| format!("{}.position is missing.", self.place))
    }

    /// One of a fixed set of values.
    fn choice<T>(
        &mut self,
        name: &'static str,
        known: &[&'static str],
        find: impl Fn(&str) -> Option<T>,
    ) -> Result<Option<T>, String> {
        let Some(text) = self.text(name)? else {
            return Ok(None);
        };
        find(&text)
            .map(Some)
            .ok_or_else(|| self.wrong(name, &format!("one of: {}", known.join(", "))))
    }

    fn need_choice<T>(
        &mut self,
        name: &'static str,
        known: &[&'static str],
        find: impl Fn(&str) -> Option<T>,
    ) -> Result<T, String> {
        self.choice(name, known, find)?
            .ok_or_else(|| format!("{}.{name} is missing.", self.place))
    }

    fn area(&mut self) -> Result<Area, String> {
        self.need_choice("area", &areas(), Area::from_key)
    }

    fn kind(&mut self) -> Result<DeviceKind, String> {
        self.need_choice("kind", &kinds(), DeviceKind::from_id)
    }

    /// Fails for a field nothing asked for, which is most likely a mistake.
    fn done(self) -> Result<(), String> {
        match self
            .values
            .keys()
            .find(|key| !self.used.contains(&key.as_str()))
        {
            None => Ok(()),
            Some(key) => {
                let key: String = key.chars().take(40).collect();
                Err(format!(
                    "{}.{key:?} does not belong there. Possible: {}.",
                    self.place,
                    self.used.join(", ")
                ))
            }
        }
    }
}

fn edit(index: usize, value: &Value) -> Result<Edit, String> {
    let mut fields = Fields::new(format!("edits[{index}]"), value)?;
    let what = fields.need_choice("do", &EDIT_KINDS, |text| {
        EDIT_KINDS.into_iter().find(|kind| *kind == text)
    })?;
    let edit = match what {
        "hide" => Edit::Hide {
            area: fields.area()?,
            part: fields.need_text("part")?,
            device: fields.text("device")?,
        },
        "show" => Edit::Show {
            area: fields.area()?,
            part: fields.need_text("part")?,
            at: fields.position()?,
            device: fields.text("device")?,
        },
        "move" => Edit::Move {
            area: fields.area()?,
            part: fields.need_text("part")?,
            to: fields.need_position()?,
            device: fields.text("device")?,
        },
        "width" => Edit::Width {
            area: fields.area()?,
            column: fields.need_text("part")?,
            width: fields
                .get("width")
                .and_then(Value::as_f64)
                .ok_or_else(|| fields.wrong("width", "a number"))? as f32,
        },
        "sort" => Edit::Sort {
            area: fields.area()?,
            column: fields.need_text("part")?,
            descending: fields.flag("descending")?.unwrap_or(false),
        },
        "tabs" => {
            let sides = Side::ALL.map(Side::id);
            let styles = TabStyle::ALL.map(TabStyle::id);
            Edit::Tabs {
                side: fields.choice("side", &sides, Side::from_id)?,
                style: fields.choice("style", &styles, TabStyle::from_id)?,
            }
        }
        "device_list" => {
            let sides = ListSide::ALL.map(ListSide::id);
            Edit::DeviceList(fields.need_choice("side", &sides, ListSide::from_id)?)
        }
        "graph_size" => {
            let sizes = GraphSize::ALL.map(GraphSize::id);
            Edit::GraphSize {
                kind: fields.kind()?,
                size: fields.need_choice("size", &sizes, GraphSize::from_id)?,
                device: fields.text("device")?,
            }
        }
        "hide_device" => Edit::HideDevice(fields.need_text("device")?),
        "show_device" => Edit::ShowDevice(fields.need_text("device")?),
        "use_shared_setup" => Edit::UseSharedSetup(fields.need_text("device")?),
        "move_device" => Edit::MoveDevice {
            device: fields.need_text("device")?,
            to: fields.need_position()?,
        },
        "hide_kind" => Edit::HideKind(fields.kind()?),
        "show_kind" => Edit::ShowKind(fields.kind()?),
        "view_all" | "all_adapters" => {
            let on = fields
                .flag("on")?
                .ok_or_else(|| format!("{}.on is missing.", fields.place))?;
            if what == "view_all" {
                Edit::ViewAll(on)
            } else {
                Edit::AllAdapters(on)
            }
        }
        _ => unreachable!("every kind is listed above"),
    };
    fields.done()?;
    Ok(edit)
}

fn edits(fields: &mut Fields) -> Result<Option<Vec<Edit>>, String> {
    let Some(value) = fields.get("edits") else {
        return Ok(None);
    };
    let list = value
        .as_array()
        .ok_or_else(|| fields.wrong("edits", "a list"))?;
    if list.len() > MAX_EDITS {
        return Err(format!("Use {MAX_EDITS} edits or fewer in one request."));
    }
    list.iter()
        .enumerate()
        .map(|(index, value)| edit(index, value))
        .collect::<Result<_, _>>()
        .map(Some)
}

/// Read the arguments of a tool. The error says what is wrong in words the
/// tool can act on.
pub fn parse(name: &str, arguments: &Value) -> Result<Request, String> {
    let empty = json!({});
    let arguments = if arguments.is_null() {
        &empty
    } else {
        arguments
    };
    let mut fields = Fields::new("arguments".to_string(), arguments)?;
    let request = match name {
        "get_parts" => Request::Parts,
        "read_layouts" => Request::Layouts,
        "change_layout" => Request::Change {
            layout: fields.text("layout")?,
            edits: edits(&mut fields)?
                .filter(|edits| !edits.is_empty())
                .ok_or("arguments.edits is missing.")?,
        },
        "create_layout" => Request::Create {
            name: fields.need_text("name")?,
            copy_of: fields.text("copy_of")?,
            edits: edits(&mut fields)?.unwrap_or_default(),
        },
        "rename_layout" => Request::Rename {
            layout: fields.need_text("layout")?,
            name: fields.need_text("name")?,
        },
        "switch_layout" => Request::Switch {
            layout: fields.need_text("layout")?,
        },
        "set_theme" => Request::SetTheme(fields.need_choice("theme", &THEMES, |text| {
            THEMES.contains(&text).then(|| text.to_string())
        })?),
        "suggest_command" => Request::SuggestCommand(SuggestedCommand {
            name: fields.need_text("name")?,
            program: fields.need_text("program")?,
            options: fields.text("options")?.unwrap_or_default(),
            start_folder: fields.text("start_folder")?.unwrap_or_default(),
            ask: fields.flag("ask")?.unwrap_or(false),
            admin: fields.flag("admin")?.unwrap_or(false),
            replaces: fields.text("replaces")?,
        }),
        _ => return Err("There is no such tool.".to_string()),
    };
    fields.done()?;
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_list_never_changes() {
        assert_eq!(list(), list());
        let names: Vec<&str> = list()
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| match tool["name"].as_str().unwrap() {
                name if exists(name) => Box::leak(name.to_string().into_boxed_str()) as &str,
                name => panic!("{name}"),
            })
            .collect();
        assert_eq!(
            names,
            [
                "get_parts",
                "read_layouts",
                "change_layout",
                "create_layout",
                "rename_layout",
                "switch_layout",
                "set_theme",
                "suggest_command"
            ]
        );
        assert!(!exists("end_task"));
    }

    #[test]
    fn every_edit_can_be_asked_for() {
        let some = |what: &str| match what {
            "hide" | "show" => json!({ "do": what, "area": "columns", "part": "cpu" }),
            "move" => {
                json!({ "do": what, "area": "disk_numbers", "part": "model", "position": 0, "device": "Disk 0" })
            }
            "width" => json!({ "do": what, "area": "columns", "part": "cpu", "width": 90 }),
            "sort" => json!({ "do": what, "area": "columns", "part": "cpu", "descending": true }),
            "tabs" => json!({ "do": what, "side": "bottom", "style": "icons" }),
            "device_list" => json!({ "do": what, "side": "automatic" }),
            "graph_size" => json!({ "do": what, "kind": "disk", "size": "large" }),
            "hide_device" | "show_device" | "use_shared_setup" => {
                json!({ "do": what, "device": "Disk 0" })
            }
            "move_device" => json!({ "do": what, "device": "Disk 0", "position": 2 }),
            "hide_kind" | "show_kind" => json!({ "do": what, "kind": "gpu" }),
            _ => json!({ "do": what, "on": true }),
        };
        let edits: Vec<Value> = EDIT_KINDS.into_iter().map(some).collect();
        let request = parse("change_layout", &json!({ "edits": edits })).unwrap();
        let Request::Change {
            layout: None,
            edits,
        } = request
        else {
            panic!("{request:?}");
        };
        assert_eq!(edits.len(), EDIT_KINDS.len());
        assert_eq!(
            edits[2],
            Edit::Move {
                area: Area::Numbers(DeviceKind::Disk),
                part: "model".to_string(),
                to: 0,
                device: Some("Disk 0".to_string()),
            }
        );
    }

    #[test]
    fn a_wrong_argument_explains_itself() {
        let error = |name: &str, arguments: Value| parse(name, &arguments).unwrap_err();
        let edit = |value: Value| error("change_layout", json!({ "edits": [value] }));
        assert_eq!(
            edit(json!({ "do": "explode" })),
            format!("edits[0].do has to be one of: {}.", EDIT_KINDS.join(", "))
        );
        assert_eq!(
            edit(json!({ "do": "hide", "area": "columns" })),
            "edits[0].part is missing."
        );
        assert!(
            edit(json!({ "do": "hide", "area": "sidebar", "part": "x" })).contains("tabs, columns")
        );
        assert_eq!(
            edit(json!({ "do": "move", "area": "columns", "part": "cpu", "position": -1 })),
            "edits[0].position has to be a whole number from 0."
        );
        assert!(
            edit(json!({ "do": "view_all", "on": true, "colour": "red" }))
                .contains("\"colour\" does not belong there. Possible: do, on.")
        );
        assert_eq!(
            error("change_layout", json!({})),
            "arguments.edits is missing."
        );
        assert_eq!(
            error("change_layout", json!([])),
            "arguments has to be an object."
        );
        assert!(error("set_theme", json!({ "theme": "pink" })).contains("dark, light, system"));
        assert!(error("get_parts", json!({ "x": 1 })).contains("\"x\""));
        assert_eq!(
            error(
                "suggest_command",
                json!({ "name": "a", "program": "b", "admin": "yes" })
            ),
            "arguments.admin has to be true or false."
        );
        let many = vec![json!({ "do": "view_all", "on": true }); MAX_EDITS + 1];
        assert!(error("change_layout", json!({ "edits": many })).contains("or fewer"));
    }

    #[test]
    fn missing_arguments_are_fine_where_none_are_needed() {
        assert_eq!(parse("get_parts", &Value::Null), Ok(Request::Parts));
        assert_eq!(parse("read_layouts", &json!({})), Ok(Request::Layouts));
        assert_eq!(
            parse("create_layout", &json!({ "name": "Work" })),
            Ok(Request::Create {
                name: "Work".to_string(),
                copy_of: None,
                edits: Vec::new()
            })
        );
    }
}
