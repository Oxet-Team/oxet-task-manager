//! Changing how much processor time a process gets: the Priority menu and the
//! warning before Realtime.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    Point, Styled, Window, div, point, px,
};
use tm_core::{
    AppCommand, PermanentPriorities, Priority, ProcessKey, ProcessSnapshot, ProcessTarget, one_line,
};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    GetPriorityClass, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::customize::{popup, popup_row};
use crate::own_commands::{close_button, dialog};
use crate::process_menu::Submenu;
use crate::theme::{MENU_LIT, rgb};
use crate::{DIM, ModalState, SpikeApp, accent_button, flat_action_button, settings_row};

/// `row` is the choice the arrow keys are on.
#[derive(Clone)]
pub(crate) struct PriorityMenu {
    at: Point<Pixels>,
    row: Option<usize>,
    title: String,
    targets: Vec<ProcessTarget>,
    /// What all of them have now. None if they differ or it is not known.
    now: Option<Priority>,
    /// Whether the next choice is kept for every start.
    permanent: bool,
    /// It was on when the menu opened, so there is something to turn off.
    saved: bool,
}

/// What someone picked in the menu.
pub(crate) enum Picked {
    Priority(PriorityChange),
    /// The Permanent switch.
    Permanent,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PriorityChange {
    pub targets: Vec<ProcessTarget>,
    pub priority: Priority,
    pub permanent: bool,
}

impl PriorityChange {
    /// Keeping one always needs the helper, Realtime only without
    /// administrator rights.
    fn needs_setup(&self, elevated: bool, ready: bool) -> bool {
        !ready && (self.permanent || (self.priority == Priority::Realtime && !elevated))
    }

    fn command(&self, elevated: bool, ready: bool) -> AppCommand {
        let (targets, priority) = (self.targets.clone(), self.priority);
        let command = if self.permanent {
            AppCommand::KeepPriority { targets, priority }
        } else {
            AppCommand::SetPriority { targets, priority }
        };
        if self.needs_setup(elevated, ready) {
            AppCommand::SetUpPriorityHelper {
                then: Some(Box::new(command)),
            }
        } else {
            command
        }
    }
}

/// The program files of the processes, each once and in lower case.
fn file_names(targets: &[ProcessTarget]) -> Vec<String> {
    let mut names: Vec<String> = targets
        .iter()
        .map(|target| target.name.to_lowercase())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Where the menu opens without a mouse.
pub(crate) fn middle_of(window: &Window) -> Point<Pixels> {
    let size = window.viewport_size();
    point(
        px(size.width.as_f32() / 2.0 - 120.0),
        px(size.height.as_f32() / 4.0),
    )
}

/// Asked right when the menu opens, because only Details collects it. It is
/// only for the check mark, so a process ID that is used again does no harm.
fn priority_now(key: ProcessKey) -> Option<Priority> {
    // SAFETY: The handle is checked by `ok`, only read from, and closed once.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, key.pid).ok()?;
        let class = GetPriorityClass(handle);
        let _ = CloseHandle(handle);
        Priority::from_class(class)
    }
}

/// The one that all of them have.
fn shared(mut all: impl Iterator<Item = Option<Priority>>) -> Option<Priority> {
    let first = all.next()??;
    all.all(|other| other == Some(first)).then_some(first)
}

fn title(name: &str, count: usize) -> String {
    if count > 1 {
        format!("Priority of {name} · {count} processes")
    } else {
        format!("Priority of {name}")
    }
}

/// The row after a key press, starting at the current priority.
fn next_choice(row: Option<usize>, now: Option<Priority>, down: bool) -> usize {
    // The Permanent switch is the last row.
    let count = Priority::ALL.len() + 1;
    let current = now.unwrap_or(Priority::Normal);
    let row = row.or_else(|| Priority::ALL.iter().position(|choice| *choice == current));
    let row = row.unwrap_or(0);
    if down {
        (row + 1) % count
    } else {
        (row + count - 1) % count
    }
}

impl PriorityMenu {
    pub(crate) fn new(
        process: &ProcessSnapshot,
        targets: Vec<ProcessTarget>,
        at: Point<Pixels>,
        kept: &PermanentPriorities,
    ) -> Self {
        let names = file_names(&targets);
        let saved = !names.is_empty() && names.iter().all(|name| kept.of(name).is_some());
        Self {
            at,
            row: None,
            title: title(&process.display_name(), targets.len()),
            now: shared(targets.iter().map(|target| priority_now(target.key))),
            targets,
            permanent: saved,
            saved,
        }
    }

    pub(crate) fn step(&mut self, down: bool) {
        self.row = Some(next_choice(self.row, self.now, down));
    }

    pub(crate) fn start_at_current(&mut self) {
        self.row = Priority::ALL
            .iter()
            .position(|choice| Some(*choice) == self.now);
    }

    /// What the arrow keys chose. Enter alone keeps things as they are.
    pub(crate) fn choice(&self) -> Option<Picked> {
        self.row.map(|row| self.picked(row))
    }

    fn picked(&self, row: usize) -> Picked {
        match Priority::ALL.get(row) {
            Some(priority) => Picked::Priority(PriorityChange {
                targets: self.targets.clone(),
                priority: *priority,
                permanent: self.permanent,
            }),
            None => Picked::Permanent,
        }
    }
}

impl SpikeApp {
    pub(crate) fn open_priority_menu(
        &mut self,
        process: &ProcessSnapshot,
        targets: Vec<ProcessTarget>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.priority_menu = Some(PriorityMenu::new(process, targets, at, &self.permanent()));
        cx.notify();
    }

    /// Keys while the Priority menu is open.
    pub(crate) fn handle_priority_menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.priority_menu else {
            return;
        };
        match key {
            "down" | "up" => menu.step(key == "down"),
            "enter" => match menu.choice() {
                Some(picked) => self.pick_priority(picked, cx),
                None => self.priority_menu = None,
            },
            "escape" => self.priority_menu = None,
            _ => return,
        }
        cx.notify();
    }

    /// What is kept for every start.
    pub(crate) fn permanent(&self) -> PermanentPriorities {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.system.integration.priorities.clone())
            .unwrap_or_default()
    }

    /// The open priority choices, on their own or beside the menu of a process.
    fn open_priorities(&mut self) -> Option<&mut PriorityMenu> {
        match &mut self.menu {
            Some(menu) => match &mut menu.submenu {
                Some(Submenu::Priority(choices)) => Some(choices),
                _ => None,
            },
            None => self.priority_menu.as_mut(),
        }
    }

    pub(crate) fn pick_priority(&mut self, picked: Picked, cx: &mut Context<Self>) {
        match picked {
            Picked::Priority(change) => self.set_priority(change, cx),
            Picked::Permanent => {
                let Some(choices) = self.open_priorities() else {
                    return;
                };
                if choices.saved {
                    let names = file_names(&choices.targets);
                    self.priority_menu = None;
                    self.send_command(AppCommand::ForgetPriorities { names }, cx);
                } else {
                    // Nothing happens until a priority is picked.
                    choices.permanent = !choices.permanent;
                }
                cx.notify();
            }
        }
    }

    /// Without the menu, so without the Permanent switch.
    pub(crate) fn set_priority_once(
        &mut self,
        targets: Vec<ProcessTarget>,
        priority: Priority,
        cx: &mut Context<Self>,
    ) {
        let change = PriorityChange {
            targets,
            priority,
            permanent: false,
        };
        self.set_priority(change, cx);
    }

    /// Change it, after a warning or an explanation if there has to be one.
    fn set_priority(&mut self, change: PriorityChange, cx: &mut Context<Self>) {
        self.priority_menu = None;
        self.menu = None;
        let ready = self.permanent().ready;
        if change.priority == Priority::Realtime || change.needs_setup(self.is_elevated(), ready) {
            self.modal = ModalState::Priority(change);
            cx.notify();
        } else {
            self.confirm_priority(&change, cx);
        }
    }

    pub(crate) fn confirm_priority(&mut self, change: &PriorityChange, cx: &mut Context<Self>) {
        let command = change.command(self.is_elevated(), self.permanent().ready);
        self.send_command(command, cx);
    }

    fn is_elevated(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.system.integration.elevated)
    }
}

/// A row for each priority, and the Permanent switch below them.
pub(crate) fn priority_rows(menu: &PriorityMenu, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let row = |index: usize| {
        let priority = Priority::ALL.get(index);
        let mut row = popup_row(("priority", index)).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                if let Some(picked) = this.open_priorities().map(|menu| menu.picked(index)) {
                    this.pick_priority(picked, cx);
                }
                cx.stop_propagation();
            }),
        );
        row = match priority {
            Some(priority) => row
                .child(priority.label())
                .children((menu.now == Some(*priority)).then_some("✓")),
            None => {
                let state = match (menu.permanent, menu.saved) {
                    (true, true) => "On",
                    (true, false) => "Now pick one",
                    (false, _) => "Off",
                };
                row.border_t_1()
                    .border_color(rgb(0x3a3a3a))
                    .child("Permanent")
                    .child(div().text_xs().text_color(rgb(DIM)).child(state))
            }
        };
        if menu.row == Some(index) {
            row = row.bg(rgb(MENU_LIT));
        }
        row.into_any_element()
    };
    (0..=Priority::ALL.len()).map(row).collect()
}

pub(crate) fn priority_menu(
    app: &SpikeApp,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let menu = app.priority_menu.as_ref()?;
    let content = div()
        .id("priority-menu")
        .child(
            div()
                .px_3()
                .py_1()
                .text_xs()
                .text_color(rgb(DIM))
                .truncate()
                .child(menu.title.clone()),
        )
        .children(priority_rows(menu, cx));
    let height = 30.0 * (Priority::ALL.len() + 1) as f32 + 34.0;
    Some(popup(menu.at, height, viewport, content, cx))
}

/// Title, text and button of the question before a change.
fn question(change: &PriorityChange, setup: bool) -> (&'static str, String, &'static str) {
    let names = file_names(&change.targets);
    let who = match (&change.targets[..], &names[..]) {
        (_, [_]) if change.permanent => one_line(&change.targets[0].name).to_string(),
        (_, many) if change.permanent => format!("{} programs", many.len()),
        ([only], _) => one_line(&only.name).to_string(),
        (many, _) => format!("{} processes", many.len()),
    };
    let realtime = change.priority == Priority::Realtime;
    let mut text = if realtime {
        format!(
            "Set {who} to Realtime? It then goes before almost everything else, also before parts of Windows. If it is busy, the mouse, the keyboard and sound can stop until you restart the PC. High is enough for nearly every program."
        )
    } else {
        format!(
            "{who} gets the priority {} now and every time it starts.",
            change.priority.label()
        )
    };
    if realtime && change.permanent {
        text += " This happens every time it starts. If the PC is cut off while it runs, Oxet pauses this until you turn it on again in Settings.";
    }
    if change.permanent {
        text += match names.len() {
            1 => " This counts for every program with that file name.",
            _ => " This counts for every program with one of their file names.",
        };
    }
    if setup {
        text += " Windows only lets administrators do this, so Oxet sets up a small helper. You approve it once.";
        text += if realtime && change.permanent {
            " It stays running for this and uses about 2 MB of RAM."
        } else {
            " It closes again after a few seconds."
        };
        text += " You can remove it in Settings.";
    }
    let title = match (realtime, change.permanent) {
        (true, true) => "Realtime at every start can freeze your PC",
        (true, false) => "Realtime can freeze your PC",
        (false, _) => "Keep this priority",
    };
    let button = match (setup, realtime) {
        (true, _) => "Set up and continue",
        (false, true) => "Set to Realtime",
        (false, false) => "Keep it",
    };
    (title, text, button)
}

pub(crate) fn priority_dialog(
    app: &SpikeApp,
    change: &PriorityChange,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let setup = change.needs_setup(app.is_elevated(), app.permanent().ready);
    let (title, text, button) = question(change, setup);
    let change = change.clone();
    dialog("priority-dialog", title, &text)
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(close_button(cx))
                .child(accent_button(
                    "priority-confirm",
                    button,
                    cx.listener(move |this, _, _, cx| this.confirm_priority(&change, cx)),
                )),
        )
        .into_any_element()
}

/// Rows for Settings > Permanent priorities.
pub(crate) fn priority_settings(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let kept = app.permanent();
    let (text, label, command) = if kept.ready {
        (
            "On. Turn on Permanent in the Priority menu of a process to keep its priority. Removing the helper also removes everything listed here.",
            "Remove helper",
            AppCommand::RemovePriorityHelper,
        )
    } else {
        (
            "Keeps the priority of a program for every start, and allows Realtime without running Oxet as administrator. Windows asks for an administrator once. Uses about 2 MB of RAM, and only stays running for a permanent Realtime.",
            "Set up",
            AppCommand::SetUpPriorityHelper { then: None },
        )
    };
    let mut rows = vec![settings_row(
        "Priority helper",
        text,
        flat_action_button(
            "settings-priority-helper",
            label,
            true,
            cx.listener(move |this, _, _, cx| this.send_command(command.clone(), cx)),
        ),
    )];
    if kept.paused {
        rows.push(settings_row(
            "Realtime is paused",
            "The PC was cut off while a program ran as Realtime, so programs below that are set to it start normally for now.",
            flat_action_button(
                "settings-priority-resume",
                "Turn on again",
                kept.ready,
                cx.listener(|this, _, _, cx| this.send_command(AppCommand::ResumeRealtime, cx)),
            ),
        ));
    }
    for (index, (name, priority)) in kept.choices.iter().enumerate() {
        let names = vec![name.clone()];
        let paused = kept.paused && *priority == Priority::Realtime;
        let text = format!(
            "{} every time it starts{}",
            priority.label(),
            if paused { ", but paused now." } else { "." }
        );
        rows.push(settings_row(
            &one_line(name),
            &text,
            flat_action_button(
                ("settings-priority", index),
                "Remove",
                kept.ready,
                cx.listener(move |this, _, _, cx| {
                    let names = names.clone();
                    this.send_command(AppCommand::ForgetPriorities { names }, cx);
                }),
            ),
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_table::tests::process;
    use crate::process_targets;

    #[test]
    fn the_check_mark_needs_all_processes_to_agree() {
        let high = Some(Priority::High);
        assert_eq!(shared([high, high].into_iter()), high);
        assert_eq!(shared([high, Some(Priority::Low)].into_iter()), None);
        assert_eq!(shared([high, None].into_iter()), None);
        assert_eq!(shared([None, high].into_iter()), None);
        assert_eq!(shared(std::iter::empty()), None);
    }

    #[test]
    fn the_priority_of_a_running_process_is_known() {
        let own = ProcessKey {
            pid: std::process::id(),
            start_time_100ns: 1,
        };
        assert!(priority_now(own).is_some());
    }

    #[test]
    fn arrow_keys_start_at_the_current_priority() {
        let row = |priority| Priority::ALL.iter().position(|choice| *choice == priority);
        let below = next_choice(None, Some(Priority::Normal), true);
        assert_eq!(Some(below), row(Priority::BelowNormal));
        let above = next_choice(None, None, false);
        assert_eq!(Some(above), row(Priority::AboveNormal));
        // Around the ends.
        assert_eq!(next_choice(Some(5), None, true), 6);
        assert_eq!(next_choice(Some(6), None, true), 0);
        assert_eq!(next_choice(Some(0), None, false), 6);
    }

    fn change(targets: Vec<ProcessTarget>, priority: Priority, permanent: bool) -> PriorityChange {
        PriorityChange {
            targets,
            priority,
            permanent,
        }
    }

    #[test]
    fn the_question_says_what_it_is_about() {
        let one = process_targets(&[&process(10, 1)]);
        let two = process_targets(&[&process(10, 1), &process(11, 1)]);
        let text = |targets: &[ProcessTarget], permanent, setup| {
            question(
                &change(targets.to_vec(), Priority::Realtime, permanent),
                setup,
            )
            .1
        };
        assert!(text(&one, false, false).starts_with(&format!("Set {} to", one[0].name)));
        assert!(text(&two, false, false).starts_with("Set 2 processes to"));
        assert!(!text(&one, false, false).contains("administrator"));
        assert!(text(&one, false, true).contains("administrator"));
        assert!(!text(&one, false, true).contains("every time"));
        assert!(text(&one, true, false).contains("every time"));
        let high = question(&change(one.clone(), Priority::High, true), true).1;
        assert!(high.contains("High") && !high.contains("Realtime"));
        assert!(high.contains("file name"));
        // Only a permanent Realtime keeps the helper running.
        assert!(high.contains("closes again") && !high.contains("RAM"));
        assert!(text(&one, true, true).contains("MB of RAM"));
        assert!(!text(&one, false, true).contains("MB of RAM"));
    }

    #[test]
    fn the_helper_is_set_up_only_when_it_is_needed() {
        use Priority::{High, Realtime};
        let needs = |priority, permanent, elevated, ready| {
            change(Vec::new(), priority, permanent).needs_setup(elevated, ready)
        };
        assert!(!needs(High, false, false, false));
        assert!(needs(High, true, false, false));
        assert!(needs(High, true, true, false));
        assert!(needs(Realtime, false, false, false));
        assert!(!needs(Realtime, false, true, false));
        for priority in Priority::ALL {
            assert!(!needs(priority, true, false, true));
        }
        let keep = change(Vec::new(), High, true);
        let command = AppCommand::KeepPriority {
            targets: Vec::new(),
            priority: High,
        };
        assert_eq!(keep.command(false, true), command);
        let then = Some(Box::new(command));
        assert_eq!(
            keep.command(false, false),
            AppCommand::SetUpPriorityHelper { then }
        );
    }

    #[test]
    fn the_switch_starts_on_only_if_every_program_is_kept() {
        let (first, mut second) = (process(10, 1), process(11, 1));
        second.name = "second.exe".into();
        let targets = process_targets(&[&first, &second]);
        let mut kept = PermanentPriorities::default();
        let on = |kept: &PermanentPriorities| {
            PriorityMenu::new(&first, targets.clone(), Point::default(), kept).permanent
        };
        assert!(!on(&kept));
        kept.choices
            .insert(first.name.to_lowercase(), Priority::High);
        assert!(!on(&kept));
        kept.choices.insert("second.exe".into(), Priority::Low);
        assert!(on(&kept));
    }
}
