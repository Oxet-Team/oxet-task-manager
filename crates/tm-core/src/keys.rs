//! Keyboard shortcuts, and which of them a person can change.

use std::collections::BTreeMap;

use crate::parts::Page;

/// Keys with a name instead of a character, and how they are shown.
const NAMED: [(&str, &str); 12] = [
    ("space", "Space"),
    ("backspace", "Backspace"),
    ("delete", "Delete"),
    ("insert", "Insert"),
    ("up", "Up"),
    ("down", "Down"),
    ("left", "Left"),
    ("right", "Right"),
    ("home", "Home"),
    ("end", "End"),
    ("pageup", "Page Up"),
    ("pagedown", "Page Down"),
];
/// In files, instead of keys.
const NONE: &str = "none";
const DEFAULT: &str = "default";
/// These always work the same, whatever is held down with them.
const FIXED: [&str; 3] = ["escape", "enter", "tab"];

/// A key and what is held down with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// One character in lower case, or a name such as `delete` or `f5`.
    pub key: String,
}

fn name_of(key: &str) -> Option<String> {
    if let Some((_, label)) = NAMED.iter().find(|(id, _)| *id == key) {
        return Some((*label).to_string());
    }
    let number = key.strip_prefix('f')?.parse::<u8>().ok()?;
    ((1..=24).contains(&number) && key == format!("f{number}")).then(|| format!("F{number}"))
}

/// The character of a key that types one.
fn character(key: &str) -> Option<char> {
    let mut characters = key.chars();
    let first = characters.next()?;
    let one = characters.next().is_none();
    (one && !first.is_control() && !first.is_whitespace()).then_some(first)
}

impl Keys {
    pub fn new(ctrl: bool, alt: bool, shift: bool, key: &str) -> Self {
        Self {
            ctrl,
            alt,
            shift,
            key: key.to_lowercase(),
        }
    }

    /// Read `ctrl+shift+f`. The order and capital letters do not matter.
    pub fn parse(text: &str) -> Option<Self> {
        let text: String = text.split_whitespace().collect::<String>().to_lowercase();
        let mut keys = Self::new(false, false, false, "");
        let mut rest = text.as_str();
        loop {
            let (held, after) = if let Some(after) = rest.strip_prefix("ctrl+") {
                (&mut keys.ctrl, after)
            } else if let Some(after) = rest.strip_prefix("alt+") {
                (&mut keys.alt, after)
            } else if let Some(after) = rest.strip_prefix("shift+") {
                (&mut keys.shift, after)
            } else {
                break;
            };
            if std::mem::replace(held, true) {
                return None;
            }
            rest = after;
        }
        let known = character(rest).is_some() || name_of(rest).is_some() || FIXED.contains(&rest);
        keys.key = rest.to_string();
        known.then_some(keys)
    }

    /// As in files, such as `ctrl+shift+f`.
    pub fn id(&self) -> String {
        self.write(["ctrl+", "alt+", "shift+"], &self.key)
    }

    /// As on screen, such as `Ctrl+Shift+F`.
    pub fn label(&self) -> String {
        let key = name_of(&self.key).unwrap_or_else(|| match character(&self.key) {
            // Georgian has capitals, but most fonts do not.
            Some('\u{10D0}'..='\u{10FF}') => self.key.clone(),
            _ => self.key.to_uppercase(),
        });
        self.write(["Ctrl+", "Alt+", "Shift+"], &key)
    }

    fn write(&self, held: [&str; 3], key: &str) -> String {
        let mut text = String::new();
        for (name, down) in held.into_iter().zip([self.ctrl, self.alt, self.shift]) {
            if down {
                text.push_str(name);
            }
        }
        text + key
    }
}

/// Something a shortcut can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeyAction {
    Processes,
    Performance,
    Details,
    Services,
    StartupApps,
    Users,
    Settings,
    Customize,
    Search,
    CommandCenter,
    RunTask,
    Pause,
    EndTask,
    EndTree,
    Efficiency,
    Priority,
    OpenInDetails,
    SelectParent,
    OpenLocation,
    CopyDetails,
    PreviousDevice,
    NextDevice,
    ViewAll,
    AllAdapters,
}

impl KeyAction {
    pub const ALL: [Self; 24] = [
        Self::Processes,
        Self::Performance,
        Self::Details,
        Self::Services,
        Self::StartupApps,
        Self::Users,
        Self::Settings,
        Self::Customize,
        Self::Search,
        Self::CommandCenter,
        Self::RunTask,
        Self::Pause,
        Self::EndTask,
        Self::EndTree,
        Self::Efficiency,
        Self::Priority,
        Self::OpenInDetails,
        Self::SelectParent,
        Self::OpenLocation,
        Self::CopyDetails,
        Self::PreviousDevice,
        Self::NextDevice,
        Self::ViewAll,
        Self::AllAdapters,
    ];

    /// Name used in files. A published name never changes.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Processes => "processes",
            Self::Performance => "performance",
            Self::Details => "details",
            Self::Services => "services",
            Self::StartupApps => "startup_apps",
            Self::Users => "users",
            Self::Settings => "settings",
            Self::Customize => "customize",
            Self::Search => "search",
            Self::CommandCenter => "command_center",
            Self::RunTask => "run_task",
            Self::Pause => "pause",
            Self::EndTask => "end_task",
            Self::EndTree => "end_tree",
            Self::Efficiency => "efficiency",
            Self::Priority => "priority",
            Self::OpenInDetails => "open_in_details",
            Self::SelectParent => "select_parent",
            Self::OpenLocation => "open_location",
            Self::CopyDetails => "copy_details",
            Self::PreviousDevice => "previous_device",
            Self::NextDevice => "next_device",
            Self::ViewAll => "view_all",
            Self::AllAdapters => "all_adapters",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Processes => "Processes",
            Self::Performance => "Performance",
            Self::Details => "Details",
            Self::Services => "Services",
            Self::StartupApps => "Startup apps",
            Self::Users => "Users",
            Self::Settings => "Settings",
            Self::Customize => "Customize",
            Self::Search => "Search",
            Self::CommandCenter => "Command center",
            Self::RunTask => "Run new task",
            Self::Pause => "Pause or resume",
            Self::EndTask => "End task",
            Self::EndTree => "End process tree",
            Self::Efficiency => "Efficiency mode",
            Self::Priority => "Priority",
            Self::OpenInDetails => "Open in Details",
            Self::SelectParent => "Select parent",
            Self::OpenLocation => "Open file location",
            Self::CopyDetails => "Copy details",
            Self::PreviousDevice => "Previous device",
            Self::NextDevice => "Next device",
            Self::ViewAll => "View all",
            Self::AllAdapters => "Show all adapters",
        }
    }

    const fn default_keys(self) -> Option<&'static str> {
        Some(match self {
            Self::Processes => "ctrl+1",
            Self::Performance => "ctrl+2",
            Self::Details => "ctrl+3",
            Self::Services => "ctrl+4",
            Self::StartupApps => "ctrl+5",
            Self::Users => "ctrl+6",
            Self::Settings => "ctrl+,",
            Self::Customize => "ctrl+e",
            Self::Search => "ctrl+f",
            Self::CommandCenter => "ctrl+k",
            Self::EndTask => "delete",
            Self::CopyDetails => "ctrl+c",
            Self::PreviousDevice => "[",
            Self::NextDevice => "]",
            Self::ViewAll => "v",
            Self::AllAdapters => "a",
            Self::RunTask
            | Self::Pause
            | Self::EndTree
            | Self::Efficiency
            | Self::Priority
            | Self::OpenInDetails
            | Self::SelectParent
            | Self::OpenLocation => return None,
        })
    }

    /// The shortcut it has until someone changes it.
    pub fn default(self) -> Option<Keys> {
        self.default_keys().and_then(Keys::parse)
    }

    /// Where it works. `None` is everywhere.
    pub const fn pages(self) -> Option<&'static [Page]> {
        match self {
            Self::Processes
            | Self::Performance
            | Self::Details
            | Self::Services
            | Self::StartupApps
            | Self::Users
            | Self::Settings
            | Self::Customize
            | Self::Search
            | Self::CommandCenter
            | Self::RunTask => None,
            Self::Pause => Some(&[Page::Processes, Page::Performance]),
            Self::EndTask
            | Self::EndTree
            | Self::Efficiency
            | Self::Priority
            | Self::OpenInDetails
            | Self::SelectParent
            | Self::OpenLocation
            | Self::CopyDetails => Some(&[Page::Processes, Page::Details]),
            Self::PreviousDevice | Self::NextDevice | Self::ViewAll | Self::AllAdapters => {
                Some(&[Page::Performance])
            }
        }
    }

    /// Whether holding the keys down does it again and again.
    pub const fn repeats(self) -> bool {
        matches!(self, Self::PreviousDevice | Self::NextDevice)
    }

    /// Whether it does something on a page. `None` as the page is Settings.
    pub fn works_on(self, page: Option<Page>) -> bool {
        match (self.pages(), page) {
            (None, _) => true,
            (Some(pages), Some(page)) => pages.contains(&page),
            (Some(_), None) => false,
        }
    }

    fn meets(self, other: Self) -> bool {
        match (self.pages(), other.pages()) {
            (Some(pages), Some(others)) => pages.iter().any(|page| others.contains(page)),
            _ => true,
        }
    }

    /// Why these keys cannot do this, if they cannot.
    pub fn refuses(self, keys: &Keys) -> Option<&'static str> {
        let key = keys.key.as_str();
        let typed = character(key);
        if FIXED.contains(&key) {
            return Some("Esc, Enter and Tab always work the same.");
        }
        if keys.ctrl && keys.alt {
            return Some("Ctrl and Alt together type characters on many keyboards.");
        }
        if keys.alt && matches!(key, "f4" | "space") {
            return Some("Windows uses these keys itself.");
        }
        if keys.shift && typed.is_some_and(|typed| !typed.is_alphabetic()) {
            return Some("Use the character that Shift types here, such as ! or ?.");
        }
        if keys.ctrl || keys.alt {
            return None;
        }
        match (key, typed) {
            ("space" | "backspace", _) => Some("This key is for searching. Hold Ctrl or Alt too."),
            ("up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown", _) => {
                Some("This key moves through lists. Hold Ctrl or Alt too.")
            }
            (_, None) => None,
            (_, Some(typed)) => {
                let nothing_typed = matches!(self.pages(), Some([Page::Performance]));
                if !nothing_typed {
                    Some("Characters alone are for searching. Hold Ctrl or Alt too.")
                } else if ('1'..='9').contains(&typed) {
                    Some("1 to 9 open the devices in Performance.")
                } else {
                    None
                }
            }
        }
    }
}

/// The shortcuts in use. Only what differs from the start is kept, so a later
/// version can add or improve the others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shortcuts {
    changed: BTreeMap<KeyAction, Option<Keys>>,
}

/// What is wrong with a shortcut in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutMistake {
    /// ID of the action.
    pub action: String,
    pub message: String,
}

impl Shortcuts {
    pub fn keys(&self, action: KeyAction) -> Option<Keys> {
        match self.changed.get(&action) {
            Some(keys) => keys.clone(),
            None => action.default(),
        }
    }

    pub fn is_changed(&self, action: KeyAction) -> bool {
        self.changed.contains_key(&action)
    }

    pub fn any_changed(&self) -> bool {
        !self.changed.is_empty()
    }

    /// What the pressed keys do on a page. `None` as the page is Settings.
    pub fn action(&self, pressed: &Keys, page: Option<Page>) -> Option<KeyAction> {
        let find = |keys: &Keys| {
            KeyAction::ALL
                .into_iter()
                .filter(|action| action.works_on(page))
                .find(|action| self.keys(*action).as_ref() == Some(keys))
        };
        find(pressed).or_else(|| {
            let without_shift = Keys {
                shift: false,
                ..pressed.clone()
            };
            pressed.shift.then(|| find(&without_shift))?
        })
    }

    /// Another action that has these keys and would get in the way.
    pub fn taken_by(&self, action: KeyAction, keys: &Keys) -> Option<KeyAction> {
        KeyAction::ALL
            .into_iter()
            .filter(|other| *other != action && other.meets(action))
            .find(|other| self.keys(*other).as_ref() == Some(keys))
    }

    /// Give an action these keys and take them from any other.
    pub fn give(&mut self, action: KeyAction, keys: Keys) {
        while let Some(other) = self.taken_by(action, &keys) {
            self.clear(other);
        }
        self.set(action, Some(keys));
    }

    pub fn clear(&mut self, action: KeyAction) {
        self.set(action, None);
    }

    fn set(&mut self, action: KeyAction, keys: Option<Keys>) {
        if keys == action.default() {
            self.changed.remove(&action);
        } else {
            self.changed.insert(action, keys);
        }
    }

    /// The changed ones, for files. `none` is no shortcut.
    pub fn entries(&self) -> BTreeMap<String, String> {
        self.changed
            .iter()
            .map(|(action, keys)| {
                let keys = keys.as_ref().map_or_else(|| NONE.to_string(), Keys::id);
                (action.id().to_string(), keys)
            })
            .collect()
    }

    /// Use one entry of a file, whatever the others are.
    fn read(&mut self, id: &str, text: &str) -> Result<KeyAction, String> {
        let Some(action) = KeyAction::from_id(id) else {
            return Err(format!("There is no action called \"{id}\"."));
        };
        let keys = match text.trim().to_lowercase().as_str() {
            NONE => None,
            DEFAULT => action.default(),
            text => {
                let keys = Keys::parse(text).ok_or_else(|| {
                    format!(
                        "\"{id}\" has to be keys such as \"ctrl+shift+p\", \"{NONE}\" or \"{DEFAULT}\"."
                    )
                })?;
                if let Some(reason) = action.refuses(&keys) {
                    return Err(format!("\"{id}\" cannot use {}. {reason}", keys.id()));
                }
                Some(keys)
            }
        };
        self.set(action, keys);
        Ok(action)
    }

    /// These shortcuts with the ones of a file. Others stay as they are.
    pub fn with(&self, entries: &BTreeMap<String, String>) -> Result<Self, ShortcutMistake> {
        let mut next = self.clone();
        let mistake = |id: &str, message| ShortcutMistake {
            action: id.to_string(),
            message,
        };
        let mut named = Vec::new();
        for (id, text) in entries {
            let action = next
                .read(id, text)
                .map_err(|message| mistake(id, message))?;
            named.push(action);
        }
        // Only now, because two can trade places.
        for action in named {
            if let Some(keys) = next.keys(action)
                && let Some(other) = next.taken_by(action, &keys)
            {
                let message = format!(
                    "\"{}\" uses {} too. Give one of them other keys, or \"{NONE}\".",
                    other.id(),
                    keys.id()
                );
                return Err(mistake(action.id(), message));
            }
        }
        Ok(next)
    }

    /// These shortcuts with some of another person. What they bring wins: an
    /// action that had the same keys here has none afterwards.
    pub fn taking(&self, entries: &BTreeMap<String, String>) -> Result<Self, ShortcutMistake> {
        let mut next = self.clone();
        let mistake = |id: &str, message| ShortcutMistake {
            action: id.to_string(),
            message,
        };
        let mut named: Vec<KeyAction> = Vec::new();
        for (id, text) in entries {
            let action = next
                .read(id, text)
                .map_err(|message| mistake(id, message))?;
            let keys = next.keys(action);
            let same = |other: &&KeyAction| other.meets(action) && next.keys(**other) == keys;
            if let Some(keys) = &keys
                && let Some(other) = named.iter().find(same)
            {
                let message = format!("\"{}\" uses {} too.", other.id(), keys.id());
                return Err(mistake(id, message));
            }
            named.push(action);
        }
        for action in named {
            if let Some(keys) = next.keys(action) {
                next.give(action, keys);
            }
        }
        Ok(next)
    }

    /// Like [`Self::with`], but leaves out what cannot be used.
    pub fn with_usable(&self, entries: &BTreeMap<String, String>) -> Self {
        let mut next = self.clone();
        for (id, text) in entries {
            let _ = next.read(id, text);
        }
        for action in KeyAction::ALL {
            if next.is_changed(action)
                && let Some(keys) = next.keys(action)
            {
                next.give(action, keys);
            }
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Keys {
        Keys::parse(text).unwrap_or_else(|| panic!("{text} can be read"))
    }

    #[test]
    fn shortcuts_of_another_person_win_over_mine() {
        let entry = |action: KeyAction, keys: &str| (action.id().to_string(), keys.to_string());
        let (first, second) = (KeyAction::Processes, KeyAction::Performance);
        let mut mine = Shortcuts::default();
        mine.give(first, keys("ctrl+shift+y"));
        // They only sent this one, and the keys are taken here.
        let next = mine
            .taking(&[entry(second, "ctrl+shift+y")].into())
            .unwrap();
        assert_eq!(next.keys(second), Some(keys("ctrl+shift+y")));
        assert_eq!(next.keys(first), None);
        // Two can trade places.
        let traded = [
            entry(first, &second.default().unwrap().id()),
            entry(second, &first.default().unwrap().id()),
        ];
        let next = Shortcuts::default().taking(&traded.into()).unwrap();
        assert_eq!(next.keys(first), second.default());
        assert_eq!(next.keys(second), first.default());
        // A file that contradicts itself is a mistake.
        let both = [entry(first, "ctrl+shift+y"), entry(second, "ctrl+shift+y")];
        assert!(mine.taking(&both.into()).is_err());
        assert!(mine.taking(&[entry(first, "ctrl+banana")].into()).is_err());
    }

    fn entries(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        list.iter()
            .map(|(id, keys)| (id.to_string(), keys.to_string()))
            .collect()
    }

    #[test]
    fn keys_are_read_and_written() {
        for (text, id, label) in [
            ("ctrl+f", "ctrl+f", "Ctrl+F"),
            ("Shift + Ctrl + F5", "ctrl+shift+f5", "Ctrl+Shift+F5"),
            ("ctrl++", "ctrl++", "Ctrl++"),
            ("+", "+", "+"),
            ("alt+pagedown", "alt+pagedown", "Alt+Page Down"),
            ("DELETE", "delete", "Delete"),
            ("ctrl+ფ", "ctrl+ფ", "Ctrl+ფ"),
        ] {
            let keys = keys(text);
            assert_eq!((keys.id().as_str(), keys.label().as_str()), (id, label));
            assert_eq!(Keys::parse(&keys.id()), Some(keys));
        }
        for text in [
            "",
            "ctrl",
            "ctrl+",
            "ctrl+ctrl+a",
            "ctrl+ab",
            "win+e",
            "f0",
            "f25",
            "f05",
        ] {
            assert_eq!(Keys::parse(text), None, "{text}");
        }
    }

    #[test]
    fn the_defaults_are_allowed_and_meet_no_other() {
        let shortcuts = Shortcuts::default();
        for action in KeyAction::ALL {
            assert_eq!(
                action.default().is_some(),
                action.default_keys().is_some(),
                "{action:?}"
            );
            if let Some(keys) = shortcuts.keys(action) {
                assert_eq!(action.refuses(&keys), None, "{action:?}");
                assert_eq!(shortcuts.taken_by(action, &keys), None, "{action:?}");
            }
        }
    }

    #[test]
    fn ids_are_different() {
        let ids: std::collections::BTreeSet<_> = KeyAction::ALL.map(KeyAction::id).into();
        assert_eq!(ids.len(), KeyAction::ALL.len());
    }

    #[test]
    fn keys_oxet_or_windows_needs_are_refused() {
        for text in [
            "escape",
            "ctrl+enter",
            "shift+tab",
            "up",
            "shift+pagedown",
            "backspace",
            "space",
            "f",
            "shift+f",
            "7",
            "alt+f4",
            "alt+space",
            // Types a character on many keyboards.
            "ctrl+alt+e",
            // Reported as the character it types, such as "!".
            "ctrl+shift+1",
        ] {
            assert!(KeyAction::Pause.refuses(&keys(text)).is_some(), "{text}");
        }
        for text in [
            "ctrl+up",
            "f5",
            "shift+f5",
            "insert",
            "alt+p",
            "ctrl+shift+p",
            "ctrl+!",
            "ctrl+space",
        ] {
            assert_eq!(KeyAction::Pause.refuses(&keys(text)), None, "{text}");
        }
    }

    #[test]
    fn letters_alone_work_where_nothing_is_typed() {
        assert_eq!(KeyAction::ViewAll.refuses(&keys("g")), None);
        assert_eq!(KeyAction::ViewAll.refuses(&keys("0")), None);
        // Opens the third device.
        assert!(KeyAction::ViewAll.refuses(&keys("3")).is_some());
        assert!(KeyAction::ViewAll.refuses(&keys("down")).is_some());
    }

    #[test]
    fn an_action_only_runs_where_it_works() {
        let shortcuts = Shortcuts::default();
        let find = |text, page| shortcuts.action(&keys(text), page);
        assert_eq!(
            find("delete", Some(Page::Processes)),
            Some(KeyAction::EndTask)
        );
        assert_eq!(
            find("delete", Some(Page::Details)),
            Some(KeyAction::EndTask)
        );
        assert_eq!(find("delete", Some(Page::Services)), None);
        assert_eq!(find("delete", None), None);
        assert_eq!(find("v", Some(Page::Processes)), None);
        assert_eq!(find("v", Some(Page::Performance)), Some(KeyAction::ViewAll));
        assert_eq!(find("ctrl+f", None), Some(KeyAction::Search));
        assert_eq!(find("alt+f", None), None);
    }

    #[test]
    fn shift_only_matters_when_a_shortcut_uses_it() {
        let mut shortcuts = Shortcuts::default();
        let page = Some(Page::Processes);
        let pressed = keys("ctrl+shift+f");
        assert_eq!(shortcuts.action(&pressed, page), Some(KeyAction::Search));
        shortcuts.give(KeyAction::Pause, pressed.clone());
        assert_eq!(shortcuts.action(&pressed, page), Some(KeyAction::Pause));
        assert_eq!(
            shortcuts.action(&keys("ctrl+f"), page),
            Some(KeyAction::Search)
        );
    }

    #[test]
    fn keys_belong_to_one_action_at_a_time() {
        let mut shortcuts = Shortcuts::default();
        let find = keys("ctrl+f");
        assert_eq!(
            shortcuts.taken_by(KeyAction::Pause, &find),
            Some(KeyAction::Search)
        );
        assert_eq!(shortcuts.taken_by(KeyAction::Search, &find), None);
        shortcuts.give(KeyAction::Pause, find.clone());
        assert_eq!(shortcuts.keys(KeyAction::Search), None);
        assert_eq!(shortcuts.keys(KeyAction::Pause), Some(find.clone()));
        // And back to the start, which takes them from Pause again.
        shortcuts.give(KeyAction::Search, find);
        assert_eq!(shortcuts, Shortcuts::default());
    }

    #[test]
    fn the_same_keys_can_do_different_things_on_different_pages() {
        let mut shortcuts = Shortcuts::default();
        let f5 = keys("f5");
        shortcuts.give(KeyAction::EndTree, f5.clone());
        assert_eq!(shortcuts.taken_by(KeyAction::ViewAll, &f5), None);
        shortcuts.give(KeyAction::ViewAll, f5.clone());
        assert_eq!(
            shortcuts.action(&f5, Some(Page::Processes)),
            Some(KeyAction::EndTree)
        );
        assert_eq!(
            shortcuts.action(&f5, Some(Page::Performance)),
            Some(KeyAction::ViewAll)
        );
        // Everywhere takes them from both.
        shortcuts.give(KeyAction::RunTask, f5);
        assert_eq!(shortcuts.keys(KeyAction::EndTree), None);
        assert_eq!(shortcuts.keys(KeyAction::ViewAll), None);
    }

    #[test]
    fn new_shortcuts_of_oxet_give_way_to_ones_in_use() {
        // From before the Command center existed.
        let read = Shortcuts::default().with_usable(&entries(&[("search", "ctrl+k")]));
        assert_eq!(read.keys(KeyAction::Search), Some(keys("ctrl+k")));
        assert_eq!(read.keys(KeyAction::CommandCenter), None);
        assert_eq!(
            Shortcuts::default().action(&keys("ctrl+k"), None),
            Some(KeyAction::CommandCenter)
        );
    }

    #[test]
    fn a_cleared_shortcut_stays_cleared() {
        let mut shortcuts = Shortcuts::default();
        shortcuts.clear(KeyAction::EndTask);
        // It never had one, so this changes nothing.
        shortcuts.clear(KeyAction::RunTask);
        let kept = shortcuts.entries();
        assert_eq!(kept, entries(&[("end_task", "none")]));
        let read = Shortcuts::default().with(&kept).unwrap();
        assert_eq!(read.keys(KeyAction::EndTask), None);
        assert!(read.is_changed(KeyAction::EndTask));
        assert_eq!(read, shortcuts);
    }

    #[test]
    fn a_file_changes_only_what_it_names() {
        let start = Shortcuts::default()
            .with(&entries(&[("pause", "f5"), ("search", "ctrl+j")]))
            .unwrap();
        let next = start
            .with(&entries(&[("search", "default"), ("run_task", "Ctrl+N")]))
            .unwrap();
        assert_eq!(
            next.entries(),
            entries(&[("pause", "f5"), ("run_task", "ctrl+n")])
        );
        // Two can trade places in one step.
        let traded = start
            .with(&entries(&[
                ("processes", "ctrl+2"),
                ("performance", "ctrl+1"),
            ]))
            .unwrap();
        assert_eq!(
            traded.action(&keys("ctrl+1"), None),
            Some(KeyAction::Performance)
        );
    }

    #[test]
    fn a_mistake_in_a_file_is_explained() {
        for (id, text, reason) in [
            ("pause", "ctrl+f", "\"search\" uses ctrl+f too"),
            ("pause", "f", "Ctrl or Alt"),
            ("pause", "ctrl+banana", "such as \"ctrl+shift+p\""),
            ("paus", "f5", "no action called \"paus\""),
        ] {
            let mistake = Shortcuts::default()
                .with(&entries(&[(id, text)]))
                .unwrap_err();
            assert_eq!(mistake.action, id);
            assert!(mistake.message.contains(reason), "{}", mistake.message);
        }
    }

    #[test]
    fn reading_at_the_start_keeps_what_can_be_used() {
        let read = Shortcuts::default().with_usable(&entries(&[
            ("pause", "f5"),
            ("run_task", "f"),
            ("later_version", "f6"),
            ("efficiency", "???"),
            // The person chose it, so the one from Oxet gives way.
            ("open_location", "ctrl+c"),
        ]));
        assert_eq!(read.keys(KeyAction::Pause), Some(keys("f5")));
        assert_eq!(read.keys(KeyAction::RunTask), None);
        assert_eq!(read.keys(KeyAction::Efficiency), None);
        assert_eq!(read.keys(KeyAction::OpenLocation), Some(keys("ctrl+c")));
        assert_eq!(read.keys(KeyAction::CopyDetails), None);
        let both =
            Shortcuts::default().with_usable(&entries(&[("pause", "f5"), ("end_task", "f5")]));
        let having = [KeyAction::Pause, KeyAction::EndTask]
            .into_iter()
            .filter(|action| both.keys(*action) == Some(keys("f5")))
            .count();
        assert_eq!(having, 1);
    }
}
