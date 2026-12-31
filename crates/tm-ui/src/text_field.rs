//! One line of text that can be typed into, moved around in and pasted into.

/// The caret is a byte position between two characters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TextField {
    text: String,
    caret: usize,
    /// Everything is selected, so the next key replaces it.
    selected: bool,
}

/// What a key press did to a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldKey {
    /// The text changed.
    Changed,
    /// Only the caret or the selection moved.
    Moved,
    /// Not a key for a text field.
    Ignored,
}

impl TextField {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            caret: text.len(),
            selected: false,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.text.clear();
        self.caret = 0;
        self.selected = false;
    }

    pub(crate) fn is_selected(&self) -> bool {
        self.selected && !self.text.is_empty()
    }

    pub(crate) fn select_all(&mut self) {
        self.selected = true;
        self.caret = self.text.len();
    }

    /// The field lost the keyboard.
    pub(crate) fn leave(&mut self) {
        self.selected = false;
    }

    /// Type or paste. Line breaks become spaces.
    pub(crate) fn insert(&mut self, typed: &str) {
        self.replace_selection();
        let typed: String = typed
            .trim_end_matches(['\r', '\n'])
            .replace("\r\n", " ")
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        self.text.insert_str(self.caret, &typed);
        self.caret += typed.len();
    }

    fn replace_selection(&mut self) -> bool {
        let selected = std::mem::take(&mut self.selected);
        if selected {
            self.text.clear();
            self.caret = 0;
        }
        selected
    }

    fn before(&self) -> Option<usize> {
        let (index, _) = self.text[..self.caret].char_indices().next_back()?;
        Some(index)
    }

    fn after(&self) -> Option<usize> {
        let next = self.text[self.caret..].chars().next()?;
        Some(self.caret + next.len_utf8())
    }

    /// Handle a key other than typing and pasting.
    pub(crate) fn key(&mut self, key: &str, control: bool) -> FieldKey {
        let before = self.text.len();
        match key {
            "backspace" => {
                if !self.replace_selection()
                    && let Some(start) = self.before()
                {
                    self.text.replace_range(start..self.caret, "");
                    self.caret = start;
                }
            }
            "delete" => {
                if !self.replace_selection()
                    && let Some(end) = self.after()
                {
                    self.text.replace_range(self.caret..end, "");
                }
            }
            "left" => self.caret = self.before().unwrap_or(0),
            "right" => self.caret = self.after().unwrap_or(self.text.len()),
            "home" => self.caret = 0,
            "end" => self.caret = self.text.len(),
            "a" if control => {
                self.select_all();
                return FieldKey::Moved;
            }
            _ => return FieldKey::Ignored,
        }
        self.selected = false;
        if self.text.len() == before {
            FieldKey::Moved
        } else {
            FieldKey::Changed
        }
    }

    /// The part around the caret that fits, with the caret drawn in it.
    pub(crate) fn shown(&self, focused: bool, room: usize) -> String {
        let mut chars: Vec<char> = self.text.chars().collect();
        let mut caret = 0;
        if focused && !self.is_selected() {
            caret = self.text[..self.caret].chars().count();
            chars.insert(caret, '|');
        }
        // Keep the caret away from the right edge.
        let start = (caret + 1).saturating_sub(room);
        chars.into_iter().skip(start).take(room.max(1)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_types_pastes_and_deletes() {
        let mut field = TextField::new("");
        field.insert("caf");
        field.insert("é");
        assert_eq!(field.text(), "café");
        assert_eq!(field.key("left", false), FieldKey::Moved);
        assert_eq!(field.key("backspace", false), FieldKey::Changed);
        assert_eq!(field.text(), "caé");
        field.insert("two\r\nlines\n");
        assert_eq!(field.text(), "catwo linesé");
        assert_eq!(field.key("delete", false), FieldKey::Changed);
        assert_eq!(field.key("delete", false), FieldKey::Moved);
        assert_eq!(field.text(), "catwo lines");
        field.key("home", false);
        assert_eq!(field.key("backspace", false), FieldKey::Moved);
        field.insert("X");
        assert_eq!(field.text(), "Xcatwo lines");
        assert_eq!(field.key("up", false), FieldKey::Ignored);
        assert_eq!(field.key("a", false), FieldKey::Ignored);
    }

    #[test]
    fn a_selection_is_replaced_by_the_next_key() {
        let mut field = TextField::new("old");
        assert_eq!(field.key("a", true), FieldKey::Moved);
        assert!(field.is_selected());
        field.insert("new");
        assert_eq!(field.text(), "new");
        field.select_all();
        assert_eq!(field.key("backspace", false), FieldKey::Changed);
        assert_eq!(field.text(), "");
        let mut field = TextField::new("keep");
        field.select_all();
        field.key("left", false);
        field.insert("-");
        assert_eq!(field.text(), "kee-p");
    }

    #[test]
    fn the_caret_stays_in_view() {
        let mut field = TextField::new("0123456789");
        assert_eq!(field.shown(true, 20), "0123456789|");
        assert_eq!(field.shown(false, 20), "0123456789");
        assert_eq!(field.shown(true, 5), "6789|");
        field.key("home", false);
        assert_eq!(field.shown(true, 5), "|0123");
        assert_eq!(field.shown(false, 5), "01234");
    }

    #[test]
    fn clearing_resets_text_caret_and_selection() {
        let mut field = TextField::new("steam");
        field.select_all();
        assert!(!field.is_empty());
        assert!(field.is_selected());
        field.clear();
        assert!(field.is_empty());
        assert!(!field.is_selected());
        assert_eq!(field.shown(true, 10), "|");
        field.insert("a");
        assert_eq!(field.text(), "a");
    }
}
