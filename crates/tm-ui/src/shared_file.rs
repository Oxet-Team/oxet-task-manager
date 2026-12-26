//! One file that others may change while Oxet is open.

use std::io;
use std::path::PathBuf;

use crate::format::Mistake;
use crate::layout_store::{Found, read_file, set_aside, write_safely};

pub(crate) struct SharedFile {
    path: PathBuf,
    /// Its text as Oxet last read or wrote it.
    written: Option<String>,
    /// A text with a mistake that was already named.
    refused: Option<String>,
    /// Never write over a change nobody has looked at.
    pub shared: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Look {
    Same,
    Changed(String),
    Unusable(Mistake),
    /// It was there before. The next save writes it again.
    Gone,
    Busy,
}

impl SharedFile {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            written: None,
            refused: None,
            shared: false,
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        self.written.as_deref()
    }

    /// What happened to the file without Oxet. A mistake is named once.
    pub(crate) fn look(&mut self) -> Look {
        match read_file(&self.path) {
            Found::Busy => Look::Busy,
            Found::Missing => match self.written.take() {
                Some(_) => Look::Gone,
                None => Look::Same,
            },
            Found::Text(text) if self.written.as_deref() == Some(&text) => {
                self.refused = None;
                Look::Same
            }
            Found::Text(text) if self.refused.as_deref() == Some(&text) => Look::Same,
            Found::Text(text) => Look::Changed(text),
            Found::Unusable(mistake) if self.refused.as_deref() == Some(&mistake.message) => {
                Look::Same
            }
            Found::Unusable(mistake) => {
                self.refused = Some(mistake.message.clone());
                Look::Unusable(mistake)
            }
        }
    }

    /// Oxet now shows what this text says.
    pub(crate) fn accept(&mut self, text: String) {
        self.refused = None;
        self.written = Some(text);
    }

    /// The text has a mistake.
    pub(crate) fn refuse(&mut self, text: String) {
        self.refused = Some(text);
    }

    /// Write the file if its text is different. Returns false when someone
    /// else changed it and that has to be looked at first. A file with a
    /// mistake is moved aside, so that its text is not lost.
    pub(crate) fn write(&mut self, text: String) -> io::Result<bool> {
        let there = self.path.exists();
        if there && self.written.as_deref() == Some(&text) && !self.shared {
            return Ok(true);
        }
        let now = read_file(&self.path);
        let refused = match &now {
            Found::Text(now) => self.refused.as_deref() == Some(now),
            Found::Unusable(mistake) => self.refused.as_deref() == Some(&mistake.message),
            Found::Missing | Found::Busy => false,
        };
        let seen = match &now {
            Found::Missing => true,
            Found::Text(now) => self.written.as_deref() == Some(now),
            Found::Unusable(_) | Found::Busy => false,
        };
        // Never read, for example because another program had it open.
        let unknown = there && self.written.is_none() && !self.shared;
        if refused || unknown {
            set_aside(&self.path)?;
        } else if !seen && self.shared {
            return Ok(false);
        } else if seen && there && self.written.as_deref() == Some(&text) {
            return Ok(true);
        }
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        write_safely(&self.path, &text)?;
        self.accept(text);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_store::tests::Folder;

    #[test]
    fn a_file_nobody_could_read_is_never_written_over() {
        let folder = Folder::new("unread");
        let path = folder.0.join("a.json");
        std::fs::write(&path, "theirs").unwrap();
        // Another program had it open while Oxet started, so it is unknown.
        let mut file = SharedFile::new(path.clone());
        assert!(file.write("mine".to_string()).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
        let kept = std::fs::read_to_string(folder.0.join("a.json.damaged"));
        assert_eq!(kept.unwrap(), "theirs");
        // From here on it is Oxet's own.
        assert!(file.write("mine 2".to_string()).unwrap());
        assert!(!folder.0.join("a.json.damaged-2").exists());
    }
}
