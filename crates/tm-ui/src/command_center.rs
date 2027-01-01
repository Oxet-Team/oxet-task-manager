//! The Command center: type to find an action, tab, process or setting, and
//! Enter to use it.

use std::sync::Arc;

use gpui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ObjectFit, ParentElement, RenderImage, StatefulInteractiveElement, Styled, StyledImage, Window,
    div, img, px,
};
use tm_core::{
    AppCommand, Approval, GroupBy, KeyAction, Page, Priority, ProcessKey, ProcessSnapshot,
    ProcessTarget, ServiceAction, UserSessionAction, match_rank, parent_of,
};

use crate::keyboard::{ActionTarget, pressed, tab_of};
use crate::own_commands::{COMMAND_ICON, target_of};
use crate::process_groups::programs;
use crate::process_parts::shown_tab;
use crate::reveal::reveal_marker;
use crate::scroll_bar::scroll_bars;
use crate::search_box::SearchField;
use crate::services_page::can_run;
use crate::settings_finder::{RUN_AS_ADMIN, SETTINGS};
use crate::startup_page::can_set_enabled;
use crate::tab_bar::tab_look;
use crate::text_field::{FieldKey, TextField, field_view};
use crate::theme::{MENU_LIT, rgb};
use crate::users_page::can_control_session;
use crate::{DIM, ModalState, SpikeApp, TEXT, View, process_targets};

/// More are not worth scrolling through: typing another letter is faster.
const MOST: usize = 50;
const WIDTH: f32 = 600.0;
const ROW_HEIGHT: f32 = 36.0;
/// Rows that Page Up and Page Down skip.
const PAGE: usize = 8;

/// What an entry does.
#[derive(Debug, Clone, PartialEq)]
enum Does {
    Key(KeyAction),
    ShowDetails,
    Priority(Priority),
    Service(ServiceAction),
    OpenServices,
    StartupEnabled(bool),
    UserSession(UserSessionAction),
    Group(GroupBy),
    Own(String),
    Layout(String),
    Export,
    Import,
    Setting(&'static str),
    Process(ProcessKey),
    /// Do something with a program that was typed beside it.
    To(Act, Program),
}

/// What can be done with a program that is not selected.
#[derive(Debug, Clone, PartialEq)]
enum Act {
    Key(KeyAction),
    Own { id: String, name: String },
}

impl Act {
    /// What to type for it, in small letters.
    fn names(&self) -> Vec<String> {
        let names: &[&str] = match self {
            Self::Own { name, .. } => &[name],
            Self::Key(KeyAction::EndTask) => &["end task", "end", "kill", "close", "stop"],
            Self::Key(KeyAction::EndTree) => &["end process tree", "end tree", "kill tree"],
            Self::Key(KeyAction::Efficiency) => &[
                "efficiency mode",
                "efficiency",
                "turn on efficiency mode",
                "turn off efficiency mode",
            ],
            Self::Key(KeyAction::Priority) => &["priority", "set priority", "change priority"],
            Self::Key(KeyAction::OpenInDetails) => &["open in details", "show in details"],
            Self::Key(KeyAction::SelectParent) => &["select parent", "go to parent"],
            Self::Key(KeyAction::OpenLocation) => &["open file location", "file location"],
            Self::Key(KeyAction::CopyDetails) => &["copy details", "copy"],
            Self::Key(_) => &[],
        };
        let words = |name: &&str| {
            let name = name.to_lowercase();
            name.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        names.iter().map(words).collect()
    }

    /// The entry for doing it with a program, if that works.
    fn entry(
        &self,
        process: &ProcessSnapshot,
        targets: &[ProcessTarget],
        alone: bool,
    ) -> Option<Entry> {
        let key = process.key;
        let does = Does::To(self.clone(), Program { key, alone });
        let entry = match self {
            Self::Own { name, .. } => Entry::new(Kind::Own, name, does),
            Self::Key(action) => {
                Entry::new(Kind::Action, name_for(*action, process, targets)?, does)
            }
        };
        let name = process.display_name();
        let mut about = if name == process.name {
            format!("{name} · PID {}", key.pid)
        } else {
            format!("{name} · {} · PID {}", process.name, key.pid)
        };
        let all = matches!(
            self,
            Self::Key(KeyAction::EndTask | KeyAction::Efficiency | KeyAction::Priority)
        );
        if all && targets.len() > 1 {
            about += &format!(" · {} processes", targets.len());
        }
        Some(entry.about(about))
    }
}

/// What an action for a process is called right now, if it works.
fn name_for(
    action: KeyAction,
    process: &ProcessSnapshot,
    targets: &[ProcessTarget],
) -> Option<&'static str> {
    match action {
        KeyAction::OpenLocation if process.executable_path.is_none() => None,
        KeyAction::Efficiency if targets.iter().all(|target| target.efficiency_mode) => {
            Some("Turn off efficiency mode")
        }
        _ => Some(action.label()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Program {
    key: ProcessKey,
    /// Only this process, because its PID was typed. Otherwise everything the
    /// program's row in Processes stands for.
    alone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Tab,
    Action,
    Own,
    Layout,
    Setting,
    Process,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Tab => "Tab",
            Self::Action => "Action",
            Self::Own => "Your command",
            Self::Layout => "Layout",
            Self::Setting => "Setting",
            Self::Process => "Process",
        }
    }
}

#[derive(Clone)]
struct Entry {
    kind: Kind,
    name: String,
    /// What it is about, such as the process that an action ends.
    about: String,
    /// Other words to find it by.
    also: String,
    glyph: &'static str,
    icon: Option<Arc<RenderImage>>,
    keys: Option<String>,
    does: Does,
}

impl Entry {
    fn new(kind: Kind, name: &str, does: Does) -> Self {
        let glyph = match kind {
            Kind::Tab | Kind::Action => "\u{E945}",
            Kind::Own => COMMAND_ICON,
            Kind::Layout => "\u{E80A}",
            Kind::Setting => "\u{E713}",
            Kind::Process => "",
        };
        Self {
            kind,
            name: name.to_string(),
            about: String::new(),
            also: String::new(),
            glyph,
            icon: None,
            keys: None,
            does,
        }
    }

    fn about(mut self, about: impl Into<String>) -> Self {
        self.about = about.into();
        self
    }

    fn also(mut self, also: impl Into<String>) -> Self {
        self.also = also.into();
        self
    }
}

/// The entries that fit, best first, and how many there are in all. Processes
/// only show up once something is typed, because there are hundreds.
fn find(entries: Vec<Entry>, typed: &str) -> (Vec<Entry>, usize) {
    let nothing_typed = typed.trim().is_empty();
    let mut found: Vec<(u8, Entry)> = entries
        .into_iter()
        .filter(|entry| !(nothing_typed && entry.kind == Kind::Process))
        .filter_map(|entry| Some((match_rank(typed, &entry.name, &entry.also)?, entry)))
        .collect();
    // Entries that fit equally well keep their order.
    found.sort_by_key(|(rank, _)| *rank);
    let count = found.len();
    let found = found.into_iter().take(MOST).map(|(_, entry)| entry);
    (found.collect(), count)
}

/// Entries for an action and a program typed together, such as "end steam".
/// The action's name has to be complete, so that a few letters cannot mean a
/// program and what to do with it at once.
fn find_together(typed: &str, acts: &[Act], processes: &[ProcessSnapshot]) -> Vec<Entry> {
    let typed = typed.to_lowercase();
    let typed = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    let names: Vec<Vec<String>> = acts.iter().map(Act::names).collect();
    // Someone who is still typing the name of an action wants that action.
    let services = ["start service", "stop service", "restart service"];
    let mut whole = names.iter().flatten().map(String::as_str).chain(services);
    if whole.any(|name| name.starts_with(&typed)) {
        return Vec::new();
    }
    // The name of the program can be after the action or before it.
    let rests: Vec<(&Act, String)> = acts
        .iter()
        .zip(&names)
        .flat_map(|(act, names)| {
            let typed = &typed;
            names.iter().flat_map(move |name| {
                let after = typed.strip_prefix(name.as_str());
                let after = after.filter(|rest| rest.starts_with(' '));
                let before = typed.strip_suffix(name.as_str());
                let before = before.filter(|rest| rest.ends_with(' '));
                let rests = after.into_iter().chain(before);
                rests.map(move |rest| (act, rest.trim().to_string()))
            })
        })
        .collect();
    if rests.is_empty() {
        return Vec::new();
    }

    let programs = programs(processes);
    let mut found: Vec<(u8, String, Entry)> = Vec::new();
    for act in acts {
        let rests = || rests.iter().filter(|(of, _)| *of == act);
        for process in processes {
            let pid = process.key.pid.to_string();
            if rests().any(|(_, rest)| *rest == pid) {
                let targets = process_targets(&[process]);
                let entry = act.entry(process, &targets, true);
                found.extend(entry.map(|entry| (0, String::new(), entry)));
            }
        }
        for data in &programs {
            let process = &data.process;
            let name = process.display_name();
            let rank = rests()
                .filter_map(|(_, rest)| match_rank(rest, &name, &process.name))
                .min();
            if let Some(rank) = rank {
                let entry = act.entry(process, &data.targets, false);
                found.extend(entry.map(|entry| (rank, name.to_lowercase(), entry)));
            }
        }
    }
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    found.into_iter().map(|(_, _, entry)| entry).collect()
}

/// The row after a key press, if the key moves through the list.
fn next_row(row: usize, count: usize, key: &str, shift: bool) -> Option<usize> {
    let last = count.saturating_sub(1);
    Some(match key {
        "tab" if shift => row.saturating_sub(1),
        "down" | "tab" => (row + 1).min(last),
        "up" => row.saturating_sub(1),
        "pagedown" => (row + PAGE).min(last),
        "pageup" => row.saturating_sub(PAGE),
        _ => return None,
    })
}

/// What is typed and found while it is open. The list only changes when
/// someone types, so nothing moves away right before they press Enter.
#[derive(Clone)]
pub(crate) struct CommandCenter {
    typed: TextField,
    found: Vec<Entry>,
    count: usize,
    row: usize,
}

fn process_entry(process: &ProcessSnapshot) -> Entry {
    let name = process.display_name();
    let pid = process.key.pid;
    let about = if name == process.name {
        format!("PID {pid}")
    } else {
        format!("{} · PID {pid}", process.name)
    };
    let publisher = process.publisher.as_deref().unwrap_or_default();
    Entry::new(Kind::Process, &name, Does::Process(process.key))
        .about(about)
        .also(format!("{} {pid} {publisher}", process.name))
}

impl SpikeApp {
    pub(crate) fn open_command_center(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.modal = ModalState::Center(Box::new(CommandCenter {
            typed: TextField::default(),
            found: Vec::new(),
            count: 0,
            row: 0,
        }));
        self.look_up_commands();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn look_up_commands(&mut self) {
        let ModalState::Center(center) = &self.modal else {
            return;
        };
        let typed = center.typed.text().to_string();
        let mut entries = self.center_actions();
        entries.extend(self.center_processes());
        // What fits as a whole comes first.
        let together = find_together(&typed, &self.center_acts(), &self.processes);
        let (mut found, count) = find(entries, &typed);
        let count = count + together.len();
        found.extend(together);
        found.truncate(MOST);
        for entry in &mut found {
            let key = match entry.does {
                Does::Process(key) => Some(key),
                Does::To(_, program) => Some(program.key),
                _ => None,
            };
            if let Some(key) = key {
                let process = self.processes.iter().find(|process| process.key == key);
                let path = process.and_then(|process| process.executable_path.clone());
                entry.icon = self.resolve_icon(path.as_deref());
            }
        }
        if let ModalState::Center(center) = &mut self.modal {
            center.found = found;
            center.count = count;
            center.row = 0;
        }
        self.center_reveal.set(true);
    }

    /// Everything but the processes, as far as it works right now.
    fn center_actions(&self) -> Vec<Entry> {
        let content = &self.layouts.active().content;
        let mut entries = Vec::new();
        for action in KeyAction::ALL {
            let entry = match tab_of(action) {
                Some(page) => shown_tab(page, content).map(|view| Entry {
                    glyph: tab_look(view).1,
                    ..Entry::new(Kind::Tab, action.label(), Does::Key(action)).also("tab open go")
                }),
                None if action == KeyAction::Settings => Some(Entry {
                    glyph: "\u{E713}",
                    ..Entry::new(Kind::Tab, action.label(), Does::Key(action))
                        .also("options preferences open go")
                }),
                None => self.center_action(action),
            };
            entries.extend(entry.map(|entry| Entry {
                keys: self.shortcut_label(action),
                ..entry
            }));
        }
        if let Some((process, _, _)) = self.shortcut_target() {
            let about = process.display_name().to_string();
            entries.push(Entry::new(Kind::Action, "Show details", Does::ShowDetails).about(&about));
            for priority in Priority::ALL {
                let name = format!("Priority: {}", priority.label());
                let entry = Entry::new(Kind::Action, &name, Does::Priority(priority));
                entries.push(entry.about(&about));
            }
        }
        if self.view == View::Services {
            let service = self.selected_service();
            for (action, name) in [
                (ServiceAction::Start, "Start service"),
                (ServiceAction::Stop, "Stop service"),
                (ServiceAction::Restart, "Restart service"),
            ] {
                if let Some(service) = service.as_ref().filter(|s| can_run(action, Some(s))) {
                    let entry = Entry::new(Kind::Action, name, Does::Service(action));
                    entries.push(entry.about(&service.display_name));
                }
            }
            let entry = Entry::new(Kind::Action, "Open Services", Does::OpenServices);
            entries.push(entry.about("The one of Windows").also("windows"));
        }
        if self.view == View::StartupApps {
            let item = self.selected_startup_app();
            for (enabled, name) in [(true, "Enable startup app"), (false, "Disable startup app")] {
                if let Some(item) = item.as_ref().filter(|s| can_set_enabled(Some(s), enabled)) {
                    let entry = Entry::new(Kind::Action, name, Does::StartupEnabled(enabled));
                    entries.push(entry.about(&item.name));
                }
            }
        }
        if self.view == View::Users {
            let session = self.selected_user_session();
            for (action, name) in [
                (UserSessionAction::Disconnect, "Disconnect user"),
                (UserSessionAction::SignOut, "Sign out user"),
            ] {
                if let Some(session) = session
                    .as_ref()
                    .filter(|s| can_control_session(Some(s), action))
                {
                    let entry = Entry::new(Kind::Action, name, Does::UserSession(action));
                    entries.push(entry.about(&session.user_name));
                }
            }
        }
        if self.view == View::Processes {
            for by in GroupBy::ALL.into_iter().filter(|by| *by != self.group_by()) {
                let name = format!("Group by: {}", by.label());
                entries.push(Entry::new(Kind::Action, &name, Does::Group(by)));
            }
        }
        for command in self.own_commands.all() {
            if command.approval == Approval::Approved && self.command_works(&command.id) {
                let about = command
                    .needs_process()
                    .then(|| self.command_target())
                    .flatten()
                    .map_or_else(String::new, |target| target.process.name);
                let does = Does::Own(command.id.clone());
                entries.push(Entry::new(Kind::Own, &command.name, does).about(about));
            }
        }
        for layout in self.layouts.layouts() {
            if layout.id != self.layouts.active().id {
                let does = Does::Layout(layout.id.clone());
                entries.push(Entry::new(Kind::Layout, &layout.name, does).also("layout switch"));
            }
        }
        entries.extend(share_entries());
        let elevated = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.system.integration.elevated);
        for (title, also) in SETTINGS {
            if title != RUN_AS_ADMIN || !elevated {
                entries.push(Entry::new(Kind::Setting, title, Does::Setting(title)).also(also));
            }
        }
        entries
    }

    /// An action with a shortcut, if it does something here.
    fn center_action(&self, action: KeyAction) -> Option<Entry> {
        let page = self.view.page();
        if !action.works_on(page) {
            return None;
        }
        let entry = |name| Entry::new(Kind::Action, name, Does::Key(action));
        Some(match action {
            KeyAction::CommandCenter => return None,
            KeyAction::Customize if page.is_none() => return None,
            KeyAction::Customize => entry("Customize").also("edit layout hide move add"),
            KeyAction::Search => {
                SearchField::of(page?)?;
                entry("Search this page").also("find filter")
            }
            KeyAction::Pause if self.paused => entry("Resume").also("pause continue"),
            KeyAction::Pause => entry("Pause").also("stop freeze updates"),
            KeyAction::RunTask => entry(action.label()).also("start open program"),
            _ if !needs_process(action) => entry(action.label()),
            _ => {
                let (process, targets, _) = self.shortcut_target()?;
                let works = match action {
                    KeyAction::OpenInDetails => page != Some(Page::Details) && self.has_details(),
                    KeyAction::SelectParent => parent_of(&self.processes, &process).is_some(),
                    _ => true,
                };
                if !works {
                    return None;
                }
                let entry = entry(name_for(action, &process, &targets)?);
                let also = match action {
                    KeyAction::EndTask => "kill close stop",
                    KeyAction::EndTree => "kill close stop task",
                    _ => "",
                };
                entry.also(also).about(process.display_name())
            }
        })
    }

    fn center_processes(&self) -> Vec<Entry> {
        let content = &self.layouts.active().content;
        let shown = [Page::Processes, Page::Details];
        if !shown.iter().any(|page| shown_tab(*page, content).is_some()) {
            return Vec::new();
        }
        let mut processes: Vec<&ProcessSnapshot> = self.processes.iter().collect();
        // Of the same name, the one that started the others is usually first.
        processes.sort_by_cached_key(|process| {
            let name = process.display_name().to_lowercase();
            (name, process.key.start_time_100ns, process.key.pid)
        });
        processes.into_iter().map(process_entry).collect()
    }

    fn close_command_center(&mut self) {
        if matches!(self.modal, ModalState::Center(_)) {
            self.modal = ModalState::None;
        }
    }

    pub(crate) fn handle_center_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        let (key, modifiers) = (keystroke.key.as_str(), keystroke.modifiers);
        // AltGr reports Control and Alt together and types a character.
        let control = modifiers.control && !modifiers.alt;
        let clipboard = (control && key == "v")
            .then(|| cx.read_from_clipboard().and_then(|item| item.text()))
            .flatten();
        let own_keys = pressed(event)
            .and_then(|keys| self.shortcuts.action(&keys, self.view.page()))
            == Some(KeyAction::CommandCenter);
        cx.notify();
        if key == "escape" || own_keys {
            // The keys that opened it can still be held down.
            if !event.is_held {
                self.close_command_center();
            }
            return;
        }
        let ModalState::Center(center) = &mut self.modal else {
            return;
        };
        if key == "enter" {
            let row = center.row;
            if !event.is_held {
                self.run_found(row, window, cx);
            }
            return;
        }
        if let Some(row) = next_row(center.row, center.found.len(), key, modifiers.shift) {
            center.row = row;
            self.center_reveal.set(true);
            return;
        }
        if control && !modifiers.shift && key == "c" {
            if let Some(text) = center.typed.selected_text() {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            }
            return;
        }
        if control && !modifiers.shift && key == "x" {
            if let Some(text) = center.typed.cut_selected() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                return self.look_up_commands();
            }
            return;
        }
        if let Some(text) = clipboard {
            center.typed.insert(&text);
            return self.look_up_commands();
        }
        match center.typed.key(key, control, modifiers.shift) {
            FieldKey::Changed => return self.look_up_commands(),
            FieldKey::Moved => return,
            FieldKey::Ignored => {}
        }
        let typed = keystroke
            .key_char
            .as_deref()
            .filter(|typed| !typed.chars().any(char::is_control));
        if let Some(typed) = typed
            && modifiers.control == modifiers.alt
        {
            center.typed.insert(typed);
            self.look_up_commands();
        }
    }

    fn has_details(&self) -> bool {
        shown_tab(Page::Details, &self.layouts.active().content).is_some()
    }

    /// What can be done with a program whose name is typed too.
    fn center_acts(&self) -> Vec<Act> {
        let own =
            self.own_commands.all().iter().filter(|command| {
                command.approval == Approval::Approved && command.needs_process()
            });
        let own = own.map(|command| Act::Own {
            id: command.id.clone(),
            name: command.name.clone(),
        });
        let details = self.has_details();
        let actions = KeyAction::ALL
            .into_iter()
            .filter(|key| needs_process(*key) && (details || *key != KeyAction::OpenInDetails));
        actions.map(Act::Key).chain(own).collect()
    }

    /// The program as it is now. None if it has ended.
    fn program_target(&self, program: Program) -> Option<ActionTarget> {
        if program.alone {
            let mut processes = self.processes.iter();
            let process = processes.find(|process| process.key == program.key)?;
            return Some(self.only_process(process.clone()));
        }
        let mut programs = programs(&self.processes).into_iter();
        let data = programs.find(|data| data.process.key == program.key)?;
        let tree = self.tree_targets_for(&data);
        Some((data.process, data.targets, tree))
    }

    /// Do what a row says.
    fn run_found(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let ModalState::Center(center) = &self.modal else {
            return;
        };
        let Some(does) = center.found.get(row).map(|entry| entry.does.clone()) else {
            return;
        };
        self.modal = ModalState::None;
        window.focus(&self.focus, cx);
        cx.notify();
        let gone = "This process has ended.";
        match does {
            Does::Key(action) if needs_process(action) && self.shortcut_target().is_none() => {
                self.show_notice(false, gone, cx);
            }
            Does::Key(action) => self.run_shortcut(action, window, cx),
            Does::ShowDetails => match self.shortcut_target() {
                Some((process, _, _)) => {
                    let process = Box::new(process);
                    self.modal = ModalState::Details { process };
                }
                None => self.show_notice(false, gone, cx),
            },
            Does::Priority(priority) => match self.shortcut_target() {
                Some((_, targets, _)) => self.set_priority_once(targets, priority, cx),
                None => self.show_notice(false, gone, cx),
            },
            Does::Service(action) => {
                if let Some(service) = self.selected_service() {
                    self.request_service_action(&service, action, window, cx);
                }
            }
            Does::OpenServices => self.send_command(AppCommand::OpenServices, cx),
            Does::StartupEnabled(enabled) => {
                if let Some(item) = self.selected_startup_app() {
                    self.set_startup_app_enabled(&item, enabled, cx);
                }
            }
            Does::UserSession(action) => {
                if let Some(session) = self.selected_user_session() {
                    self.request_user_session_action(&session, action, window, cx);
                }
            }
            Does::Group(by) => self.set_group_by(by, cx),
            Does::Own(id) => {
                let target = self.command_target();
                self.run_own(&id, target, window, cx);
            }
            Does::Layout(id) => self.switch_layout(&id, cx),
            Does::Export => self.export_setup(cx),
            Does::Import => self.import_setup(cx),
            Does::Setting(title) => self.show_setting(title, window, cx),
            Does::To(act, program) => match (self.program_target(program), act) {
                (None, _) => self.show_notice(false, gone, cx),
                (Some(target), Act::Key(action)) => self.run_on(action, target, window, cx),
                (Some((process, _, _)), Act::Own { id, .. }) => {
                    self.run_own(&id, Some(target_of(&process)), window, cx);
                }
            },
            Does::Process(key) => {
                if !self.processes.iter().any(|process| process.key == key) {
                    self.show_notice(false, gone, cx);
                } else {
                    self.show_process(key, window, cx);
                }
            }
        }
    }
}

fn share_entries() -> [Entry; 2] {
    let entry = |name, does| Entry::new(Kind::Action, name, does);
    [
        entry("Export", Does::Export)
            .about("Save layouts, colors and more to a file")
            .also("share send friend shortcuts commands settings backup"),
        entry("Import", Does::Import)
            .about("Take layouts, colors and more from a file")
            .also("share add open friend shortcuts commands settings"),
    ]
}

/// Whether an action is for the selected process.
fn needs_process(action: KeyAction) -> bool {
    matches!(
        action,
        KeyAction::EndTask
            | KeyAction::EndTree
            | KeyAction::Efficiency
            | KeyAction::Priority
            | KeyAction::OpenInDetails
            | KeyAction::SelectParent
            | KeyAction::OpenLocation
            | KeyAction::CopyDetails
    )
}

/// The window, near the top so it does not jump while the list gets shorter.
pub(crate) fn command_center(
    app: &SpikeApp,
    center: &CommandCenter,
    viewport: gpui::Size<gpui::Pixels>,
    cx: &mut Context<SpikeApp>,
) -> [AnyElement; 2] {
    let (room_x, room_y) = (viewport.width.as_f32(), viewport.height.as_f32());
    let width = WIDTH.min(room_x - 24.0);
    let top = (room_y * 0.12).min(96.0);
    let list_height = (room_y - top - 110.0).clamp(ROW_HEIGHT, ROW_HEIGHT * 11.0);

    let field = div()
        .id("command-center-field")
        .flex()
        .items_center()
        .h(px(48.0))
        .px_4()
        .flex_shrink_0()
        .border_b_1()
        .border_color(rgb(0x3a3a3a))
        .aria_label("Command center")
        .child(field_view(
            &center.typed,
            true,
            "Type an action or a program, or both, such as \"end steam\"",
        ));

    let mut list = div()
        .id("command-center-list")
        .flex()
        .flex_col()
        .max_h(px(list_height))
        .track_scroll(&app.part_scrolls.command_center)
        .overflow_y_scroll();
    if center.found.is_empty() {
        let nothing = div().p_4().text_color(rgb(DIM)).child("Nothing found.");
        list = list.child(nothing);
    }
    for (index, entry) in center.found.iter().enumerate() {
        let chosen = center.row == index;
        list = list.child(found_row(app, index, entry, chosen, cx));
    }
    let more = (center.count > center.found.len()).then(|| {
        div()
            .px_4()
            .py_2()
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(0x3a3a3a))
            .text_xs()
            .text_color(rgb(DIM))
            .child(format!(
                "The first {} of {}. Type more to narrow it down.",
                center.found.len(),
                center.count
            ))
    });

    let card = div()
        .id("command-center")
        .occlude()
        .flex()
        .flex_col()
        .w(px(width))
        .overflow_hidden()
        .rounded_lg()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x2b2b2b))
        .child(field)
        .child(scroll_bars(
            "command-center-bar",
            list,
            Some(&app.part_scrolls.command_center),
            None,
        ))
        .children(more);
    let cover = || div().absolute().top_0().left_0().size_full();
    let backdrop = cover()
        .id("command-center-backdrop")
        .occlude()
        .bg(rgb(0x000000))
        .opacity(0.35)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.close_command_center();
                cx.notify();
            }),
        );
    let place = cover()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(top))
        .child(card);
    [backdrop.into_any_element(), place.into_any_element()]
}

fn found_row(
    app: &SpikeApp,
    index: usize,
    entry: &Entry,
    chosen: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let icon: AnyElement = match &entry.icon {
        Some(icon) => img(icon.clone())
            .size(px(16.0))
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        None => div()
            .font_family("Segoe Fluent Icons")
            .text_color(rgb(DIM))
            .child(entry.glyph)
            .into_any_element(),
    };
    let spoken = [&entry.name, &entry.about, entry.kind.label()]
        .into_iter()
        .filter(|text| !text.is_empty())
        .fold(String::new(), |all, text| {
            if all.is_empty() {
                text.to_string()
            } else {
                format!("{all}, {text}")
            }
        });
    let small = |text: String| {
        div()
            .flex_shrink_0()
            .text_xs()
            .text_color(rgb(DIM))
            .child(text)
    };
    let mut row = div()
        .id(("command-center-row", index))
        .relative()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .h(px(ROW_HEIGHT))
        .px_4()
        .cursor_pointer()
        .aria_label(spoken)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.run_found(index, window, cx);
            }),
        );
    row = if chosen {
        row.bg(rgb(0x2c4f72)).child(reveal_marker(
            &app.center_reveal,
            &app.part_scrolls.command_center,
        ))
    } else {
        row.hover(|style| style.bg(rgb(MENU_LIT)))
    };
    row.child(
        div()
            .flex()
            .justify_center()
            .w(px(20.0))
            .flex_shrink_0()
            .child(icon),
    )
    .child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w(px(0.0))
            .child(
                div()
                    .truncate()
                    .text_color(rgb(TEXT))
                    .child(entry.name.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .text_color(rgb(DIM))
                    .child(entry.about.clone()),
            ),
    )
    .children(entry.keys.clone().map(small))
    .child(small(entry.kind.label().to_string()))
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: Kind, name: &str) -> Entry {
        Entry::new(kind, name, Does::Setting("Theme"))
    }

    fn names(found: &[Entry]) -> Vec<&str> {
        found.iter().map(|entry| entry.name.as_str()).collect()
    }

    #[test]
    fn processes_wait_until_something_is_typed() {
        let entries = || {
            vec![
                entry(Kind::Tab, "Processes"),
                entry(Kind::Process, "Process Explorer"),
            ]
        };
        assert_eq!(names(&find(entries(), "").0), ["Processes"]);
        assert_eq!(names(&find(entries(), "  ").0), ["Processes"]);
        assert_eq!(
            names(&find(entries(), "process").0),
            ["Processes", "Process Explorer"]
        );
    }

    #[test]
    fn a_program_cannot_come_before_an_action_of_the_same_name() {
        let entries = vec![
            entry(Kind::Action, "End task"),
            entry(Kind::Process, "End task"),
        ];
        let (found, _) = find(entries, "end task");
        assert_eq!(found[0].kind, Kind::Action);
    }

    fn process(pid: u32, parent: u32, name: &str) -> ProcessSnapshot {
        ProcessSnapshot {
            name: name.to_string(),
            description: None,
            ..crate::process_table::tests::process(pid, parent)
        }
    }

    /// "name about" of what is found for the End actions and one own command.
    fn together(typed: &str) -> Vec<String> {
        let acts = [
            Act::Key(KeyAction::EndTask),
            Act::Key(KeyAction::EndTree),
            Act::Key(KeyAction::Efficiency),
            Act::Key(KeyAction::Priority),
            Act::Key(KeyAction::SelectParent),
            Act::Own {
                id: "scan".to_string(),
                name: "Scan it".to_string(),
            },
        ];
        let processes = [
            process(10, 0, "steamwebhelper.exe"),
            process(20, 0, "Steam"),
            process(21, 20, "Steam"),
            process(30, 0, "Task Host"),
        ];
        find_together(typed, &acts, &processes)
            .iter()
            .map(|entry| format!("{}: {}", entry.name, entry.about))
            .collect()
    }

    #[test]
    fn an_action_and_a_program_can_be_typed_together() {
        let end = [
            "End task: Steam · PID 20 · 2 processes",
            "End task: steamwebhelper.exe · PID 10",
        ];
        for typed in [
            "end steam",
            "End Task steam",
            "steam end",
            "  kill   STEAM ",
        ] {
            assert_eq!(together(typed), end, "{typed}");
        }
        assert_eq!(
            together("end process tree steamweb"),
            ["End process tree: steamwebhelper.exe · PID 10"]
        );
        assert_eq!(together("scan it host"), ["Scan it: Task Host · PID 30"]);
        assert_eq!(
            together("set priority steam")[0],
            "Priority: Steam · PID 20 · 2 processes"
        );
        // It goes to the parent of one process, not of all of them.
        assert_eq!(
            together("select parent steam")[0],
            "Select parent: Steam · PID 20"
        );
        assert!(together("end nothing").is_empty());
        assert!(together("steam").is_empty());
        // "end" is not a word of its own here.
        assert!(together("endsteam").is_empty());
    }

    /// Someone who is still typing "end task" means the selected process, not
    /// a program with "task" in its name.
    #[test]
    fn the_name_of_an_action_is_not_a_program() {
        for typed in [
            "end",
            "end t",
            "end task",
            "end  task ",
            "stop serv",
            "stop service",
        ] {
            assert!(together(typed).is_empty(), "{typed}");
        }
        assert_eq!(together("end task ho"), ["End task: Task Host · PID 30"]);
        assert_eq!(together("end host"), ["End task: Task Host · PID 30"]);
    }

    #[test]
    fn a_pid_means_that_process_only() {
        let found = |typed| {
            let processes = [process(20, 0, "Steam"), process(21, 20, "Steam")];
            let does = find_together(typed, &[Act::Key(KeyAction::EndTask)], &processes);
            does.into_iter().map(|entry| entry.does).collect::<Vec<_>>()
        };
        let end = |pid, alone| {
            let key = process(pid, 0, "").key;
            Does::To(Act::Key(KeyAction::EndTask), Program { key, alone })
        };
        assert_eq!(found("end 21"), [end(21, true)]);
        assert_eq!(found("end 20"), [end(20, true)]);
        assert_eq!(found("end steam"), [end(20, false)]);
        // Part of a PID could be any process.
        assert!(found("end 2").is_empty());
    }

    #[test]
    fn export_and_import_are_here_too() {
        let entries = || share_entries().to_vec();
        assert_eq!(names(&find(entries(), "export").0), ["Export"]);
        assert_eq!(names(&find(entries(), "import").0), ["Import"]);
        assert_eq!(find(entries(), "share").1, 2);
    }

    #[test]
    fn a_long_list_is_cut_and_says_so() {
        let entries = (0..80)
            .map(|index| entry(Kind::Process, &format!("svchost {index}")))
            .collect();
        let (found, count) = find(entries, "svchost");
        assert_eq!((found.len(), count), (MOST, 80));
        assert_eq!(found[0].name, "svchost 0");
    }

    #[test]
    fn keys_move_through_the_list_and_stop_at_its_ends() {
        assert_eq!(next_row(0, 3, "down", false), Some(1));
        assert_eq!(next_row(2, 3, "down", false), Some(2));
        assert_eq!(next_row(0, 3, "up", false), Some(0));
        assert_eq!(next_row(0, 3, "tab", false), Some(1));
        assert_eq!(next_row(1, 3, "tab", true), Some(0));
        assert_eq!(next_row(1, 30, "pagedown", false), Some(1 + PAGE));
        assert_eq!(next_row(3, 30, "pageup", false), Some(0));
        assert_eq!(next_row(0, 0, "down", false), Some(0));
        assert_eq!(next_row(1, 3, "left", false), None);
    }
}
