//! The person's own commands, in one file for the whole app. A layout only
//! says where a command is shown.
//!
//! Others may add and change commands in the file. Each approved command is
//! saved with a fingerprint of what the person agreed to. Without the right
//! one it waits, and cannot be used until they have looked at it.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tm_core::{Approval, CommandError, OwnCommand, forget_own_part, set_own_part};

use crate::command_dialog::{find_program, is_on_network};
use crate::format::{Mistake, check, commands_shape, without_mark};
use crate::shared_file::{Look, SharedFile};

const FILE_VERSION: u32 = 1;
const MAX_WAITING: usize = 20;
/// Each one is looked up on the disk.
const MAX_SHARED: usize = 100;

#[derive(Serialize, Deserialize)]
struct CommandsFile {
    version: u32,
    commands: Vec<CommandFile>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct CommandFile {
    #[serde(skip_serializing_if = "String::is_empty")]
    id: String,
    name: String,
    program: String,
    options: String,
    folder: String,
    ask: bool,
    admin: bool,
    /// Fingerprint of what the person agreed to.
    #[serde(skip_serializing_if = "Option::is_none")]
    approved: Option<serde_json::Value>,
}

/// Changes with everything that decides what a command does. It notices
/// mistakes and tools that do what they should not. A program that wants to do
/// harm could work it out, but then it already runs on this PC.
fn fingerprint(command: &OwnCommand) -> String {
    let flags = format!("{}{}", command.ask, command.admin);
    let texts = [
        &command.name,
        &command.program,
        &command.options,
        &command.folder,
        &flags,
    ];
    // FNV-1a, which stays the same in every version of Oxet.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in texts
        .iter()
        .flat_map(|text| text.bytes().chain(std::iter::once(0xFF)))
    {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

impl From<&OwnCommand> for CommandFile {
    fn from(command: &OwnCommand) -> Self {
        let approved = command.approval == Approval::Approved;
        Self {
            id: command.id.clone(),
            name: command.name.clone(),
            program: command.program.clone(),
            options: command.options.clone(),
            folder: command.folder.clone(),
            ask: command.ask,
            admin: command.admin,
            approved: approved.then(|| fingerprint(command).into()),
        }
    }
}

impl From<CommandFile> for OwnCommand {
    fn from(file: CommandFile) -> Self {
        let mut command = Self {
            id: file.id,
            name: file.name,
            program: file.program,
            options: file.options,
            folder: file.folder,
            ask: file.ask,
            admin: file.admin,
            approval: Approval::Waiting,
        };
        let approved = file.approved.as_ref().and_then(|value| value.as_str());
        if approved == Some(&fingerprint(&command)) {
            command.approval = Approval::Approved;
        }
        command
    }
}

/// Whether a command from someone else can be used here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fit {
    Good,
    /// ID of the same command, which is here already.
    Known(String),
    /// Its program or folder is not on this PC. It can still be chosen.
    Missing,
    /// Why it cannot be used at all.
    Refused(String),
}

/// A command in a file for someone else, or in one from them. Its ID only
/// counts in that file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedCommand {
    pub command: OwnCommand,
    pub fit: Fit,
}

impl SharedCommand {
    /// Without the approval, which is only for this PC.
    pub(crate) fn value(&self) -> serde_json::Result<serde_json::Value> {
        serde_json::to_value(CommandFile {
            approved: None,
            ..CommandFile::from(&self.command)
        })
    }
}

fn read(text: &str) -> Option<Vec<OwnCommand>> {
    let file: CommandsFile = serde_json::from_str(without_mark(text)).ok()?;
    (file.version == FILE_VERSION).then(|| file.commands.into_iter().map(Into::into).collect())
}

pub(crate) struct CommandStore {
    pub file: SharedFile,
    commands: Vec<OwnCommand>,
    /// The file could not be read. It is moved aside before the next save.
    damaged: bool,
}

/// What happened to the commands without Oxet.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct NewCommands {
    /// IDs of commands that now wait for the person.
    pub waiting: Vec<String>,
    pub mistake: Option<Mistake>,
    pub busy: bool,
}

impl CommandStore {
    /// Read the commands and make the approved ones known as parts.
    pub(crate) fn load(path: PathBuf) -> Self {
        let mut store = Self {
            file: SharedFile::new(path),
            commands: Vec::new(),
            damaged: false,
        };
        match store.file.look() {
            Look::Changed(text) => match read(&text) {
                Some(commands) => {
                    store.add_all(commands);
                    store.file.accept(text);
                }
                None => {
                    store.damaged = true;
                    store.file.refuse(text);
                }
            },
            Look::Unusable(_) | Look::Busy => store.damaged = true,
            Look::Same | Look::Gone => {}
        }
        store
    }

    /// The commands as Oxet last saved them. Changes made since then show up
    /// in [`Self::outside`].
    pub(crate) fn load_kept(path: PathBuf, text: Option<String>) -> Option<Self> {
        let mut store = Self {
            file: SharedFile::new(path),
            commands: Vec::new(),
            damaged: false,
        };
        if let Some(text) = text {
            store.add_all(read(&text)?);
            store.file.accept(text);
        }
        Some(store)
    }

    fn add_all(&mut self, commands: Vec<OwnCommand>) {
        for mut command in commands {
            if command.id.is_empty() {
                command.id = self.new_id();
            }
            if self.get(&command.id).is_none() {
                self.put(command);
            }
        }
    }

    pub(crate) fn is_damaged(&self) -> bool {
        self.damaged
    }

    pub(crate) fn all(&self) -> &[OwnCommand] {
        &self.commands
    }

    pub(crate) fn get(&self, id: &str) -> Option<&OwnCommand> {
        self.commands.iter().find(|command| command.id == id)
    }

    /// An ID no command had before. It is random, so a layout from another PC
    /// never points at a command of this one.
    pub(crate) fn new_id(&self) -> String {
        loop {
            let id = format!("{:016x}", RandomState::new().build_hasher().finish());
            if self.get(&id).is_none() {
                return id;
            }
        }
    }

    /// Add a command, or change the one with the same ID.
    pub(crate) fn put(&mut self, command: OwnCommand) {
        if command.approval == Approval::Approved {
            set_own_part(&command.id, &command.name);
        } else {
            forget_own_part(&command.id);
        }
        match self
            .commands
            .iter_mut()
            .find(|known| known.id == command.id)
        {
            Some(known) => *known = command,
            None => self.commands.push(command),
        }
    }

    pub(crate) fn delete(&mut self, id: &str) {
        forget_own_part(id);
        self.commands.retain(|command| command.id != id);
    }

    /// Returns false when someone else changed the file, which has to be
    /// looked at first.
    pub(crate) fn save(&mut self) -> io::Result<bool> {
        let file = CommandsFile {
            version: FILE_VERSION,
            commands: self.commands.iter().map(CommandFile::from).collect(),
        };
        let written = self.file.write(serde_json::to_string_pretty(&file)?)?;
        self.damaged &= !written;
        Ok(written)
    }

    /// Take over commands that were added or changed outside Oxet. They wait
    /// for the person. Ones that are missing in the file stay.
    pub(crate) fn outside(&mut self) -> NewCommands {
        let mut found = NewCommands::default();
        let text = match self.file.look() {
            Look::Same | Look::Gone => return found,
            Look::Busy => {
                found.busy = true;
                return found;
            }
            Look::Unusable(mistake) => {
                found.mistake = Some(mistake);
                return found;
            }
            Look::Changed(text) => text,
        };
        match self.changed(&text) {
            Ok(commands) => {
                for command in commands {
                    if command.approval == Approval::Waiting {
                        found.waiting.push(command.id.clone());
                    }
                    self.put(command);
                }
                self.file.accept(text);
            }
            Err(mistake) => {
                found.mistake = Some(mistake);
                self.file.refuse(text);
            }
        }
        found
    }

    /// Commands that are new in a text, or different there.
    fn changed(&self, text: &str) -> Result<Vec<OwnCommand>, Mistake> {
        let value = check(text, &commands_shape(), &BTreeSet::new())?;
        let unreadable = |error: serde_json::Error| Mistake::new(error.to_string());
        let files = match value.get("commands") {
            Some(commands) => {
                serde_json::from_value::<Vec<CommandFile>>(commands.clone()).map_err(unreadable)?
            }
            None => Vec::new(),
        };
        let mut changed: Vec<OwnCommand> = Vec::new();
        for (number, file) in files.into_iter().enumerate() {
            let mut command = OwnCommand::from(file);
            let named: String = tm_core::one_line(&command.name).chars().take(30).collect();
            let mistake = |reason: String| {
                Mistake::new(format!("Command {} (\"{named}\"): {reason}", number + 1))
            };
            if !is_command_id(&command.id) {
                return Err(mistake(
                    "\"id\" can only have small letters a to z, numbers and -.".to_string(),
                ));
            }
            if changed.iter().any(|other| other.id == command.id) && !command.id.is_empty() {
                return Err(mistake("Another command has the same \"id\".".to_string()));
            }
            let known = self.get(&command.id);
            let same = |known: &OwnCommand| {
                let known = OwnCommand {
                    approval: command.approval.clone(),
                    ..known.clone()
                };
                known == command
            };
            if known.is_some_and(same) || self.is_known(&command) {
                continue;
            }
            if let Err(reason) = complete(&mut command) {
                return Err(mistake(reason));
            }
            if command.id.is_empty() {
                if self.is_known(&command) {
                    continue;
                }
                command.id = self.new_id();
            }
            changed.push(command);
        }
        let waits = |command: &&OwnCommand| command.approval == Approval::Waiting;
        let still = self
            .commands
            .iter()
            .filter(waits)
            .filter(|known| !changed.iter().any(|command| command.id == known.id));
        if still.count() + changed.iter().filter(waits).count() > MAX_WAITING {
            return Err(Mistake::new(format!(
                "At most {MAX_WAITING} commands can wait for the person's OK."
            )));
        }
        Ok(changed)
    }

    /// Commands in a file from someone else, which was checked. None of them
    /// is approved, whatever the file says.
    pub(crate) fn read_shared(
        &self,
        commands: &serde_json::Value,
    ) -> Result<Vec<SharedCommand>, Mistake> {
        let files: Vec<CommandFile> = serde_json::from_value(commands.clone())
            .map_err(|error| Mistake::new(error.to_string()))?;
        if files.len() > MAX_SHARED {
            return Err(Mistake::new(format!(
                "A file can have at most {MAX_SHARED} commands."
            )));
        }
        let mut ids = BTreeSet::new();
        let mut found = Vec::new();
        for file in files {
            let mut command = OwnCommand {
                approval: Approval::Waiting,
                ..OwnCommand::from(file)
            };
            if !is_command_id(&command.id) {
                return Err(Mistake::new(
                    "The \"id\" of a command can only have small letters a to z, numbers and -.",
                ));
            }
            if !command.id.is_empty() && !ids.insert(command.id.clone()) {
                return Err(Mistake::new("Two commands have the same \"id\"."));
            }
            let fit = self.fit(&mut command);
            found.push(SharedCommand { command, fit });
        }
        Ok(found)
    }

    fn fit(&self, command: &mut OwnCommand) -> Fit {
        let complete = complete(command);
        let same = |known: &&OwnCommand| fingerprint(known) == fingerprint(command);
        if let Some(known) = self.commands.iter().find(same) {
            return Fit::Known(known.id.clone());
        }
        let Err(reason) = complete else {
            return Fit::Good;
        };
        if is_elsewhere(command) {
            return Fit::Refused(reason);
        }
        match command.check() {
            Ok(()) | Err(CommandError::ProgramPath) => Fit::Missing,
            Err(error) => Fit::Refused(error.to_string()),
        }
    }

    /// Add commands from someone else. They wait for the person. Returns the
    /// ID that each has here, by its ID in the file, and the new ones.
    pub(crate) fn add_shared(
        &mut self,
        shared: &[SharedCommand],
    ) -> Result<(BTreeMap<String, String>, Vec<String>), Mistake> {
        let usable = |shared: &&SharedCommand| matches!(shared.fit, Fit::Good | Fit::Missing);
        let new = shared.iter().filter(usable).count();
        let waits = |command: &&OwnCommand| command.approval == Approval::Waiting;
        if new > 0 && self.commands.iter().filter(waits).count() + new > MAX_WAITING {
            return Err(Mistake::new(format!(
                "At most {MAX_WAITING} commands can wait for your OK."
            )));
        }
        let mut ids = BTreeMap::new();
        let mut added = Vec::new();
        for SharedCommand { command, fit } in shared {
            let id = match fit {
                Fit::Refused(_) => continue,
                Fit::Known(id) => id.clone(),
                Fit::Good | Fit::Missing => {
                    let id = self.new_id();
                    self.put(OwnCommand {
                        id: id.clone(),
                        approval: Approval::Waiting,
                        ..command.clone()
                    });
                    added.push(id.clone());
                    id
                }
            };
            ids.insert(command.id.clone(), id);
        }
        Ok((ids, added))
    }

    /// Whether a command without an ID is here already.
    fn is_known(&self, command: &OwnCommand) -> bool {
        command.id.is_empty()
            && self
                .commands
                .iter()
                .any(|known| fingerprint(known) == fingerprint(command))
    }
}

fn is_command_id(id: &str) -> bool {
    id.len() <= 40
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Whether its program or folder is on another computer.
fn is_elsewhere(command: &OwnCommand) -> bool {
    let on_network = |path: &str| is_on_network(path.trim().trim_start_matches('"'));
    on_network(&command.program) || on_network(&command.folder)
}

/// Check a command as its dialog does, and write out the path of its program.
/// Paths on other computers are not touched, because looking there tells that
/// computer who is asking.
fn complete(command: &mut OwnCommand) -> Result<(), String> {
    for text in [&mut command.name, &mut command.options, &mut command.folder] {
        *text = text.trim().to_string();
    }
    if is_elsewhere(command) {
        return Err("Use a program and folder on this PC.".to_string());
    }
    let program = find_program(&command.program)
        .ok_or("Oxet can't find that program. Use its full path, or a name that is in PATH.")?;
    if program != command.program {
        command.program = program;
        // The person agreed to something else, if they did.
        command.approval = Approval::Waiting;
    }
    command.check().map_err(|error| error.to_string())?;
    if !command.folder.is_empty() && !Path::new(&command.folder).is_dir() {
        return Err("The start folder does not exist.".to_string());
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashSet;
    use tm_core::{Area, LayoutSet, own_part_id, own_parts, part};

    use crate::layout_store::{LayoutStore, LegacyTable, SharedSettings};

    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("oxet-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn store(&self) -> CommandStore {
            CommandStore::load(self.0.join("commands.json"))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn command(id: &str, approval: Approval) -> OwnCommand {
        OwnCommand {
            id: id.to_string(),
            name: "Open in Notepad".to_string(),
            program: r"C:\Windows\notepad.exe".to_string(),
            options: "\"{path}\"".to_string(),
            folder: r"C:\Windows".to_string(),
            ask: true,
            admin: true,
            approval,
        }
    }

    fn waiting() -> Approval {
        Approval::Waiting
    }

    #[test]
    fn commands_survive_a_restart() {
        let folder = Folder::new("commands");
        let mut store = folder.store();
        assert!(store.all().is_empty() && !store.is_damaged());
        store.put(command("a1", Approval::Approved));
        store.put(command("b2", waiting()));
        store.save().unwrap();
        let expected = store.all().to_vec();
        store.delete("a1");
        store.delete("b2");
        let store = folder.store();
        assert_eq!(store.all(), expected);
        assert!(part(Area::Menu, &own_part_id("a1")).is_some());
    }

    #[test]
    fn a_waiting_command_is_no_part() {
        let folder = Folder::new("waiting");
        let mut store = folder.store();
        store.put(command("a1", waiting()));
        assert_eq!(part(Area::Menu, &own_part_id("a1")), None);
        store.put(command("a1", Approval::Approved));
        assert!(part(Area::Menu, &own_part_id("a1")).is_some());
        store.delete("a1");
        assert!(own_parts(Area::Menu).is_empty());
    }

    #[test]
    fn a_damaged_file_is_kept_aside() {
        let folder = Folder::new("damaged");
        let path = folder.0.join("commands.json");
        let texts = ["{ not json", r#"{"version": 9, "commands": []}"#];
        for (text, name) in texts.into_iter().zip(["damaged", "damaged-2"]) {
            std::fs::write(&path, text).unwrap();
            let mut store = folder.store();
            assert!(store.is_damaged());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
            store.save().unwrap();
            let kept = std::fs::read_to_string(folder.0.join(format!("commands.json.{name}")));
            assert_eq!(kept.unwrap(), text);
            assert!(!folder.store().is_damaged());
        }
    }

    #[test]
    fn ids_are_never_reused() {
        let folder = Folder::new("ids");
        let mut store = folder.store();
        let mut ids = HashSet::new();
        for _ in 0..500 {
            let id = store.new_id();
            store.put(command(&id, waiting()));
            store.delete(&id);
            assert!(ids.insert(id));
        }
    }

    #[test]
    fn a_command_from_another_pc_is_skipped_and_kept() {
        let folder = Folder::new("other-pc");
        let mut set = LayoutSet::built_ins();
        set_own_part("other", "Theirs");
        set.show(Area::Menu, &own_part_id("other"));
        let mut layouts = LayoutStore::new(folder.0.join("layouts"));
        layouts.save(&set, false).unwrap();
        // This PC does not have that command.
        forget_own_part("other");
        let (legacy, shared) = (LegacyTable::default(), SharedSettings::default());
        let mut layouts = LayoutStore::new(folder.0.join("layouts"));
        let loaded = layouts.load(&[], "full", &legacy, &shared);
        assert!(loaded.damaged.is_empty());
        let content = &loaded.set.active().content;
        assert!(!content.shows(Area::Menu, &own_part_id("other")));
        assert!(content.visible(Area::Menu).len() > 3);
        layouts.save(&loaded.set, false).unwrap();
        let text = std::fs::read_to_string(folder.0.join("layouts/full.json")).unwrap();
        assert!(text.contains("command:other"));
    }

    fn write(folder: &Folder, commands: serde_json::Value) {
        let text = serde_json::json!({ "version": 1, "commands": commands }).to_string();
        std::fs::write(folder.0.join("commands.json"), text).unwrap();
    }

    fn saved(folder: &Folder) -> serde_json::Value {
        let text = std::fs::read_to_string(folder.0.join("commands.json")).unwrap();
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["commands"].clone()
    }

    #[test]
    fn a_command_from_outside_waits_and_is_in_no_menu() {
        let folder = Folder::new("outside-new");
        let mut store = folder.store();
        store.file.shared = true;
        store.put(command("a1", Approval::Approved));
        assert!(store.save().unwrap());
        assert_eq!(store.outside(), NewCommands::default());
        let new = serde_json::json!({ "name": "List", "program": "cmd", "options": "/c dir" });
        // The approved one is missing in the file. It stays.
        write(&folder, serde_json::json!([new]));
        assert!(!store.save().unwrap(), "looked at first");
        let found = store.outside();
        let [id] = found.waiting.as_slice() else {
            panic!("{found:?}")
        };
        let list = store.get(id).unwrap();
        assert_eq!(list.approval, Approval::Waiting);
        assert!(list.program.to_lowercase().ends_with(r"\system32\cmd.exe"));
        assert_eq!(part(Area::Menu, &own_part_id(id)), None);
        assert!(part(Area::Menu, &own_part_id("a1")).is_some());
        assert!(store.save().unwrap());
        assert_eq!(saved(&folder).as_array().unwrap().len(), 2);
        assert_eq!(store.outside(), NewCommands::default());
        // The same one again is not a second one.
        write(&folder, serde_json::json!([new]));
        assert_eq!(store.outside(), NewCommands::default());
        assert_eq!(store.all().len(), 2);
        for id in ["a1", id] {
            store.delete(id);
        }
    }

    #[test]
    fn changing_an_approved_command_takes_its_approval_away() {
        for field in ["name", "program", "options", "folder", "ask", "admin"] {
            let folder = Folder::new(&format!("outside-{field}"));
            let mut store = folder.store();
            let mut original = command("a1", Approval::Approved);
            original.program = r"C:\Windows\explorer.exe".to_string();
            store.put(original.clone());
            store.save().unwrap();
            let mut file = saved(&folder);
            file[0][field] = match field {
                "ask" | "admin" => false.into(),
                "program" => r"C:\Windows\regedit.exe".into(),
                "folder" => r"C:\".into(),
                _ => "other".into(),
            };
            write(&folder, file.clone());
            // While Oxet is closed, and while it is open.
            let closed = folder.store();
            assert_eq!(
                closed.get("a1").unwrap().approval,
                Approval::Waiting,
                "{field}"
            );
            let found = store.outside();
            assert_eq!(
                (found.waiting.as_slice(), found.mistake),
                (&["a1".to_string()][..], None)
            );
            assert_eq!(part(Area::Menu, &own_part_id("a1")), None);
            // Writing "approved" does not help.
            file[0]["approved"] = true.into();
            write(&folder, file);
            store.outside();
            assert_eq!(store.get("a1").unwrap().approval, Approval::Waiting);
            store.delete("a1");
        }
    }

    #[test]
    fn a_bad_command_changes_nothing_and_is_explained() {
        let folder = Folder::new("outside-bad");
        let mut store = folder.store();
        let good = serde_json::json!({ "name": "Good", "program": "cmd" });
        let long = "x".repeat(31);
        let cases = [
            (
                serde_json::json!({ "name": "A" }),
                "can't find that program",
            ),
            (
                serde_json::json!({ "name": "", "program": "cmd" }),
                "Enter a name",
            ),
            (
                serde_json::json!({ "name": long, "program": "cmd" }),
                "30 characters",
            ),
            (
                serde_json::json!({ "name": "A", "program": "no-such-program" }),
                "can't find",
            ),
            (
                serde_json::json!({ "name": "A", "program": r"\\192.0.2.1\s\a.exe" }),
                "this PC",
            ),
            (
                serde_json::json!({ "name": "A", "program": "\"//192.0.2.1/s/a.exe" }),
                "this PC",
            ),
            (
                serde_json::json!({ "name": "A", "program": "cmd", "folder": r"\\192.0.2.1\s" }),
                "this PC",
            ),
            (
                serde_json::json!({ "name": "A", "program": "cmd", "folder": r"C:\no such" }),
                "start folder does not exist",
            ),
            (
                serde_json::json!({ "name": "A", "program": "cmd", "options": "{name}" }),
                "can only use {pid}",
            ),
            (
                serde_json::json!({ "name": "a\u{202E}b", "program": "cmd" }),
                "characters",
            ),
            (
                serde_json::json!({ "name": "A", "program": r"C:\Windows\win.ini" }),
                "program file",
            ),
            (
                serde_json::json!({ "name": "A", "program": "cmd", "id": "../x" }),
                "small letters",
            ),
            (
                serde_json::json!({ "name": "A", "program": "cmd", "run": true }),
                "no \"run\" here",
            ),
        ];
        for (bad, reason) in cases {
            write(&folder, serde_json::json!([good, bad]));
            let found = store.outside();
            let mistake = found.mistake.expect(reason);
            assert!(mistake.message.contains(reason), "{mistake}");
            assert!(store.all().is_empty());
            assert_eq!(store.outside(), NewCommands::default(), "named once");
        }
        let many: Vec<_> = (0..=MAX_WAITING)
            .map(|number| serde_json::json!({ "name": format!("{number}"), "program": "cmd" }))
            .collect();
        write(&folder, serde_json::json!(many));
        assert!(
            store
                .outside()
                .mistake
                .unwrap()
                .message
                .contains("At most 20")
        );
        write(&folder, serde_json::json!(many[1..]));
        assert_eq!(store.outside().waiting.len(), MAX_WAITING);
    }
}
