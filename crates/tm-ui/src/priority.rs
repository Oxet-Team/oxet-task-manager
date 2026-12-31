//! Changing how much processor time a process gets: the Priority menu and the
//! warning before Realtime.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    Point, Styled, Window, div, point, px,
};
use tm_core::{AppCommand, Priority, ProcessKey, ProcessSnapshot, ProcessTarget};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    GetPriorityClass, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::customize::{popup, popup_row};
use crate::own_commands::{close_button, dialog};
use crate::theme::{MENU_LIT, rgb};
use crate::{DIM, ModalState, SpikeApp, accent_button};

/// `row` is the choice the arrow keys are on.
#[derive(Clone)]
pub(crate) struct PriorityMenu {
    at: Point<Pixels>,
    row: Option<usize>,
    title: String,
    targets: Vec<ProcessTarget>,
    /// What all of them have now. None if they differ or it is not known.
    now: Option<Priority>,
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
    let count = Priority::ALL.len();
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
    ) -> Self {
        Self {
            at,
            row: None,
            title: title(&process.display_name(), targets.len()),
            now: shared(targets.iter().map(|target| priority_now(target.key))),
            targets,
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
    pub(crate) fn choice(&self) -> Option<(Vec<ProcessTarget>, Priority)> {
        self.row
            .map(|row| (self.targets.clone(), Priority::ALL[row]))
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
        self.priority_menu = Some(PriorityMenu::new(process, targets, at));
        cx.notify();
    }

    /// Keys while the Priority menu is open.
    pub(crate) fn handle_priority_menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.priority_menu else {
            return;
        };
        match key {
            "down" | "up" => menu.step(key == "down"),
            "enter" => {
                let choice = menu.choice();
                self.priority_menu = None;
                if let Some((targets, priority)) = choice {
                    self.set_priority(targets, priority, cx);
                }
            }
            "escape" => self.priority_menu = None,
            _ => return,
        }
        cx.notify();
    }

    /// Change it, after a warning if it is Realtime.
    pub(crate) fn set_priority(
        &mut self,
        targets: Vec<ProcessTarget>,
        priority: Priority,
        cx: &mut Context<Self>,
    ) {
        self.priority_menu = None;
        self.menu = None;
        if priority == Priority::Realtime {
            self.modal = ModalState::Realtime(targets);
            cx.notify();
        } else {
            self.send_command(AppCommand::SetPriority { targets, priority }, cx);
        }
    }

    pub(crate) fn confirm_realtime(&mut self, targets: Vec<ProcessTarget>, cx: &mut Context<Self>) {
        let priority = Priority::Realtime;
        self.send_command(AppCommand::SetPriority { targets, priority }, cx);
    }

    fn is_elevated(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.system.integration.elevated)
    }
}

/// A row for each priority.
pub(crate) fn priority_rows(menu: &PriorityMenu, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let row = |(index, priority): (usize, Priority)| {
        let targets = menu.targets.clone();
        let mut row = popup_row(("priority", index))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.set_priority(targets.clone(), priority, cx);
                    cx.stop_propagation();
                }),
            )
            .child(priority.label())
            .children((menu.now == Some(priority)).then_some("✓"));
        if menu.row == Some(index) {
            row = row.bg(rgb(MENU_LIT));
        }
        row.into_any_element()
    };
    Priority::ALL.into_iter().enumerate().map(row).collect()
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
    let height = 30.0 * Priority::ALL.len() as f32 + 34.0;
    Some(popup(menu.at, height, viewport, content, cx))
}

fn realtime_text(targets: &[ProcessTarget], elevated: bool) -> String {
    let name = match targets {
        [only] => tm_core::one_line(&only.name).to_string(),
        many => format!("{} processes", many.len()),
    };
    let mut text = format!(
        "Set {name} to Realtime? It then goes before almost everything else, also before parts of Windows. If it is busy, the mouse, the keyboard and sound can stop until you restart the PC. High is enough for nearly every program."
    );
    if !elevated {
        text +=
            " Windows only allows it when Oxet runs as administrator, which it does not right now.";
    }
    text
}

pub(crate) fn realtime_dialog(
    app: &SpikeApp,
    targets: &[ProcessTarget],
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let text = realtime_text(targets, app.is_elevated());
    let targets = targets.to_vec();
    dialog("realtime-dialog", "Realtime can freeze your PC", &text)
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(close_button(cx))
                .child(accent_button(
                    "realtime-confirm",
                    "Set to Realtime",
                    cx.listener(move |this, _, _, cx| this.confirm_realtime(targets.clone(), cx)),
                )),
        )
        .into_any_element()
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
        assert_eq!(next_choice(Some(5), None, true), 0);
        assert_eq!(next_choice(Some(0), None, false), 5);
    }

    #[test]
    fn the_warning_says_what_it_is_about() {
        let one = process_targets(&[&process(10, 1)]);
        let two = process_targets(&[&process(10, 1), &process(11, 1)]);
        assert!(realtime_text(&one, true).starts_with(&format!("Set {} to", one[0].name)));
        assert!(realtime_text(&two, true).starts_with("Set 2 processes to"));
        assert!(!realtime_text(&one, true).contains("administrator"));
        assert!(realtime_text(&one, false).contains("administrator"));
    }
}
