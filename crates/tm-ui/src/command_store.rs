//! The person's own commands, in one file for the whole app. A layout only
//! says where a command is shown, so sharing a layout never shares a command.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tm_core::{Approval, OwnCommand, forget_own_part, set_own_part};

use crate::layout_store::write_safely;

const FILE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct CommandsFile {
    version: u32,
    commands: Vec<CommandFile>,
}

#[derive(Serialize, Deserialize)]
struct CommandFile {
    id: String,
    name: String,
    program: String,
    #[serde(default)]
    options: String,
    #[serde(default)]
    folder: String,
    #[serde(default)]
    ask: bool,
    #[serde(default)]
    admin: bool,
    /// Who suggested it, while it waits for the person's OK.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waiting_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replaces: Option<String>,
}

impl From<&OwnCommand> for CommandFile {
    fn from(command: &OwnCommand) -> Self {
        let (waiting_from, replaces) = match &command.approval {
            Approval::Approved => (None, None),
            Approval::Waiting { from, replaces } => (Some(from.clone()), replaces.clone()),
        };
        Self {
            id: command.id.clone(),
            name: command.name.clone(),
            program: command.program.clone(),
            options: command.options.clone(),
            folder: command.folder.clone(),
            ask: command.ask,
            admin: command.admin,
            waiting_from,
            replaces,
        }
    }
}

impl From<CommandFile> for OwnCommand {
    fn from(file: CommandFile) -> Self {
        Self {
            id: file.id,
            name: file.name,
            program: file.program,
            options: file.options,
            folder: file.folder,
            ask: file.ask,
            admin: file.admin,
            approval: match file.waiting_from {
                Some(from) => Approval::Waiting {
                    from,
                    replaces: file.replaces,
                },
                None => Approval::Approved,
            },
        }
    }
}

pub(crate) struct CommandStore {
    path: PathBuf,
    commands: Vec<OwnCommand>,
    /// The file could not be read. It is moved aside before the next save.
    damaged: bool,
}

impl CommandStore {
    /// Read the commands and make the approved ones known as parts.
    pub(crate) fn load(path: PathBuf) -> Self {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(_) => Some(String::new()),
        };
        let file = text.map(|text| {
            serde_json::from_str::<CommandsFile>(&text)
                .ok()
                .filter(|file| file.version == FILE_VERSION)
        });
        let damaged = matches!(file, Some(None));
        let mut store = Self {
            path,
            commands: Vec::new(),
            damaged,
        };
        for command in file.flatten().map(|file| file.commands).unwrap_or_default() {
            if store.get(&command.id).is_none() {
                store.put(command.into());
            }
        }
        store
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

    pub(crate) fn save(&mut self) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        if self.damaged {
            // Someone may still want to repair it.
            std::fs::rename(&self.path, aside(&self.path))?;
            self.damaged = false;
        }
        let file = CommandsFile {
            version: FILE_VERSION,
            commands: self.commands.iter().map(CommandFile::from).collect(),
        };
        write_safely(&self.path, serde_json::to_string_pretty(&file)?)
    }
}

/// A name nothing has yet, so an older damaged file is kept too.
fn aside(path: &Path) -> PathBuf {
    std::iter::once(path.with_extension("damaged.json"))
        .chain((2..).map(|number| path.with_extension(format!("damaged-{number}.json"))))
        .find(|path| !path.exists())
        .expect("an unused number always exists")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use tm_core::{Area, LayoutSet, own_part_id, own_parts, part};

    use crate::layout_store::{LayoutStore, LegacyTable, SharedSettings};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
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
        Approval::Waiting {
            from: "A tool".to_string(),
            replaces: Some("a1".to_string()),
        }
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
            let kept = std::fs::read_to_string(folder.0.join(format!("commands.{name}.json")));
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
}
