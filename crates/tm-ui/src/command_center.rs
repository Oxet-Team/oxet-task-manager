//! The Command center: type to find an action, tab, process or setting, and
//! Enter to use it.

use std::sync::Arc;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ObjectFit,
    ParentElement, RenderImage, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
    px,
};
use tm_core::{
    AppCommand, Approval, GroupBy, KeyAction, Page, ProcessKey, ProcessSnapshot, ServiceAction,
    match_rank,
};

use crate::keyboard::{pressed, tab_of};
use crate::own_commands::COMMAND_ICON;
use crate::process_parts::shown_tab;
use crate::reveal::reveal_marker;
use crate::scroll_bar::scroll_bars;
use crate::search_box::SearchField;
use crate::services_page::can_run;
use crate::settings_finder::{RUN_AS_ADMIN, SETTINGS};
use crate::tab_bar::tab_look;
use crate::text_field::{FieldKey, TextField};
use crate::theme::rgb;
use crate::{DIM, ModalState, SpikeApp, TEXT, View};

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
    OpenInDetails,
    Service(ServiceAction),
    OpenServices,
    Group(GroupBy),
    Own(String),
    Layout(String),
    Setting(&'static str),
    Process(ProcessKey),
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
        let (mut found, count) = find(entries, &typed);
        for entry in &mut found {
            if let Does::Process(key) = entry.does {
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
            if self.view != View::Details && shown_tab(Page::Details, content).is_some() {
                let entry = Entry::new(Kind::Action, "Open in Details", Does::OpenInDetails);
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
                if action == KeyAction::OpenLocation && process.executable_path.is_none() {
                    return None;
                }
                let on = targets.iter().all(|target| target.efficiency_mode);
                let entry = match action {
                    KeyAction::Efficiency if on => entry("Turn off efficiency mode"),
                    KeyAction::EndTask => entry(action.label()).also("kill close stop"),
                    KeyAction::EndTree => entry(action.label()).also("kill close stop task"),
                    _ => entry(action.label()),
                };
                entry.about(process.display_name())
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
        if let Some(text) = clipboard {
            center.typed.insert(&text);
            return self.look_up_commands();
        }
        match center.typed.key(key, control) {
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
            Does::OpenInDetails => match self.shortcut_target() {
                Some((process, _, _)) => self.show_in_details(process.key, window, cx),
                None => self.show_notice(false, gone, cx),
            },
            Does::Service(action) => {
                if let Some(service) = self.selected_service() {
                    self.request_service_action(&service, action, window, cx);
                }
            }
            Does::OpenServices => self.send_command(AppCommand::OpenServices, cx),
            Does::Group(by) => self.set_group_by(by, cx),
            Does::Own(id) => {
                let target = self.command_target();
                self.run_own(&id, target, window, cx);
            }
            Does::Layout(id) => self.switch_layout(&id, cx),
            Does::Setting(title) => self.show_setting(title, window, cx),
            Does::Process(key) => {
                if !self.processes.iter().any(|process| process.key == key) {
                    self.show_notice(false, gone, cx);
                } else if shown_tab(Page::Processes, &self.layouts.active().content).is_some() {
                    self.show_in_processes(key, window, cx);
                } else {
                    self.show_in_details(key, window, cx);
                }
            }
        }
    }
}

/// Whether an action is for the selected process.
fn needs_process(action: KeyAction) -> bool {
    matches!(
        action,
        KeyAction::EndTask
            | KeyAction::EndTree
            | KeyAction::Efficiency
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

    let empty = center.typed.text().is_empty();
    let selected = center.typed.is_selected();
    let text = if empty {
        "|Type an action, a process or a setting".to_string()
    } else {
        center.typed.shown(true, (width / 9.0) as usize)
    };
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
        .text_color(rgb(if empty { DIM } else { TEXT }))
        .child(
            div()
                .truncate()
                .rounded_sm()
                .bg(rgb(if selected { 0x2c4f72 } else { 0x2b2b2b }))
                .child(text),
        );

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
        row.hover(|style| style.bg(rgb(0x3a3a3a)))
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
