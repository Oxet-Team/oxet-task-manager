//! Export and import: the dialog where people pick what goes into a file, or
//! what they want from one.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    PathPromptOptions, ScrollHandle, StatefulInteractiveElement, Styled, div, px,
};
use tm_core::{Approval, one_line};

use crate::colors::swatch;
use crate::command_dialog::check_box;
use crate::layout_store::{Found, SwitcherPosition, read_file, write_safely};
use crate::outside::{OutsideNotice, folder};
use crate::scroll_bar::{ScrollBarMode, scroll_bars};
use crate::setup_file::{Mine, Pick, Row, Section, Setting, Setup};
use crate::theme::{ACCENT_LINE, ON_ACCENT, WARNING, rgb};
use crate::{DIM, MUTED, ModalState, SpikeApp, TEXT, ThemeMode, flat_action_button, settings_row};

const CARD_WIDTH: f32 = 600.0;
/// Files with more than this start with their sections closed.
const MOST_OPEN: usize = 12;

/// A name for the file that every folder can hold.
fn file_name(layout: &str) -> String {
    let letters: String = layout
        .to_lowercase()
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() {
                letter
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = letters.split_whitespace().collect();
    if words.is_empty() {
        "oxet-layout.json".to_string()
    } else {
        format!("oxet-{}.json", words.join("-"))
    }
}

/// The file's own name, safe to show.
fn shown_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    one_line(&name).chars().take(60).collect()
}

/// Write a file where the person chose, and return where it is. `own` is
/// the folder with Oxet's files.
fn save(chosen: &Path, text: &str, own: &Path) -> io::Result<PathBuf> {
    let folder = chosen.parent().unwrap_or(Path::new("")).canonicalize()?;
    if own.canonicalize().is_ok_and(|own| folder.starts_with(own)) {
        return Err(io::Error::other(
            "Oxet keeps its own files there. Choose another folder.",
        ));
    }
    let named = chosen
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("json"));
    let path = if named {
        // Windows already asked before replacing it.
        chosen.to_path_buf()
    } else {
        let name = chosen.file_name().unwrap_or_default().to_string_lossy();
        std::iter::once(format!("{name}.json"))
            .chain((2..).map(|number| format!("{name}-{number}.json")))
            .map(|name| chosen.with_file_name(name))
            .find(|path| !path.exists())
            .expect("an unused number always exists")
    };
    write_safely(&path, text)?;
    Ok(path)
}

/// Why a file cannot be read at all.
fn text_of(found: Found) -> Result<String, String> {
    match found {
        Found::Text(text) => Ok(text),
        Found::Unusable(mistake) => Err(mistake.to_string()),
        Found::Missing => Err("The file is not there anymore.".to_string()),
        Found::Busy => Err("Another program is using the file. Try again.".to_string()),
    }
}

/// What the keyboard is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Section(Section),
    Pick(Pick),
    Cancel,
    Done,
}

/// How much of a section is picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picked {
    None,
    Some,
    All,
}

#[derive(Clone)]
pub(crate) struct ShareDialog {
    /// Name of the file that is imported. `None` for an export.
    file: Option<String>,
    setup: Rc<Setup>,
    sections: Rc<Vec<(Section, Vec<Row>)>>,
    picked: BTreeSet<Pick>,
    open: BTreeSet<Section>,
    focus: Focus,
    scroll: ScrollHandle,
}

impl ShareDialog {
    /// Starts with the open layout picked.
    fn export(setup: Setup, open_layout: usize) -> Self {
        let sections = Section::ALL.map(|section| (section, setup.rows(section, None)));
        let few = sections[0].1.len() <= MOST_OPEN / 2;
        Self {
            file: None,
            setup: Rc::new(setup),
            sections: Rc::new(sections.into()),
            picked: BTreeSet::from([Pick::Layout(open_layout)]),
            // The other sections have to be in sight.
            open: few.then_some(Section::Layouts).into_iter().collect(),
            focus: Focus::Done,
            scroll: ScrollHandle::new(),
        }
    }

    /// Starts with everything picked that can be used here.
    fn import(file: String, setup: Setup, mine: &Mine) -> Self {
        let sections: Vec<(Section, Vec<Row>)> = Section::ALL
            .map(|section| (section, setup.rows(section, Some(mine))))
            .into_iter()
            .filter(|(_, rows)| !rows.is_empty())
            .collect();
        let rows = || sections.iter().flat_map(|(_, rows)| rows);
        let usable = rows().filter(|row| !row.refused).map(|row| row.pick);
        let few = rows().count() <= MOST_OPEN;
        Self {
            file: Some(file),
            picked: usable.collect(),
            open: sections
                .iter()
                .filter(|_| few || sections.len() == 1)
                .map(|(section, _)| *section)
                .collect(),
            setup: Rc::new(setup),
            sections: Rc::new(sections),
            // Enter alone must not take over what nobody looked at.
            focus: Focus::Cancel,
            scroll: ScrollHandle::new(),
        }
    }

    fn rows(&self, section: Section) -> &[Row] {
        let found = self.sections.iter().find(|(other, _)| *other == section);
        found.map_or(&[], |(_, rows)| rows)
    }

    fn usable(&self, section: Section) -> impl Iterator<Item = Pick> {
        let rows = self.rows(section).iter();
        rows.filter(|row| !row.refused).map(|row| row.pick)
    }

    fn picked_in(&self, section: Section) -> Picked {
        let all = self.usable(section).count();
        let picked = self
            .usable(section)
            .filter(|pick| self.picked.contains(pick));
        match picked.count() {
            0 => Picked::None,
            count if count == all => Picked::All,
            _ => Picked::Some,
        }
    }

    /// Every line of the list, from top to bottom.
    fn lines(&self) -> Vec<Focus> {
        let mut lines = Vec::new();
        for (section, rows) in self.sections.iter() {
            lines.push(Focus::Section(*section));
            if self.open.contains(section) {
                lines.extend(rows.iter().map(|row| Focus::Pick(row.pick)));
            }
        }
        lines
    }

    /// Where the keyboard can go.
    fn stops(&self) -> Vec<Focus> {
        let usable: BTreeSet<Pick> = Section::ALL
            .into_iter()
            .flat_map(|section| self.usable(section))
            .collect();
        let mut stops = self.lines();
        stops.retain(|line| match line {
            Focus::Section(section) => !self.rows(*section).is_empty(),
            Focus::Pick(pick) => usable.contains(pick),
            _ => true,
        });
        stops.extend([Focus::Cancel, Focus::Done]);
        stops
    }

    fn step(&mut self, forward: bool) {
        let stops = self.stops();
        let at = stops.iter().position(|stop| *stop == self.focus);
        let step = if forward { 1 } else { stops.len() - 1 };
        self.focus = stops[(at.unwrap_or(0) + step) % stops.len()];
        let line = self.lines().iter().position(|line| *line == self.focus);
        if let Some(line) = line {
            self.scroll.scroll_to_item(line);
        }
    }

    fn toggle(&mut self, pick: Pick) {
        if !self.picked.remove(&pick) {
            self.picked.insert(pick);
        }
    }

    fn toggle_section(&mut self, section: Section) {
        let all = self.picked_in(section) == Picked::All;
        let picks: Vec<Pick> = self.usable(section).collect();
        for pick in picks {
            if all {
                self.picked.remove(&pick);
            } else {
                self.picked.insert(pick);
            }
        }
    }

    fn all_picked(&self) -> bool {
        let sections = self.sections.iter().map(|(section, _)| *section);
        sections
            .filter(|section| self.usable(*section).next().is_some())
            .all(|section| self.picked_in(section) == Picked::All)
    }

    fn toggle_all(&mut self) {
        if self.all_picked() {
            self.picked.clear();
        } else {
            self.picked = Section::ALL
                .into_iter()
                .flat_map(|section| self.usable(section))
                .collect();
        }
    }

    fn open_section(&mut self, section: Section, open: bool) {
        if self.rows(section).is_empty() {
            return;
        }
        if open {
            self.open.insert(section);
        } else {
            self.open.remove(&section);
            let inside = |row: &Row| Focus::Pick(row.pick) == self.focus;
            if self.rows(section).iter().any(inside) {
                self.focus = Focus::Section(section);
            }
        }
    }

    /// The section the keyboard is in.
    fn section(&self) -> Option<Section> {
        match self.focus {
            Focus::Section(section) => Some(section),
            Focus::Pick(pick) => self
                .sections
                .iter()
                .find(|(_, rows)| rows.iter().any(|row| row.pick == pick))
                .map(|(section, _)| *section),
            Focus::Cancel | Focus::Done => None,
        }
    }

    /// What was picked. `None` for nothing.
    fn chosen(&self) -> Option<Setup> {
        // Choices for devices are part of a layout.
        let any = self.picked.iter().any(|pick| *pick != Pick::Devices);
        any.then(|| self.setup.only(&self.picked))
    }

    fn file_name(&self) -> String {
        let layouts: Vec<Pick> = self
            .picked
            .iter()
            .filter(|pick| **pick != Pick::Devices)
            .copied()
            .collect();
        match layouts.as_slice() {
            [Pick::Layout(index)] => file_name(&self.setup.layouts[*index].name),
            _ => "oxet-setup.json".to_string(),
        }
    }

    /// What to know before pressing the button.
    fn notes(&self) -> Vec<&'static str> {
        let commands = self
            .picked
            .iter()
            .any(|pick| matches!(pick, Pick::Command(_)));
        let mut notes = Vec::new();
        if self.setup.loses_buttons(&self.picked) {
            notes.push("Layouts lose the buttons of commands that are not ticked.");
        }
        match self.file {
            None => {
                if commands {
                    notes.push("The path of a program can contain your Windows user name.");
                }
                if self.picked.contains(&Pick::Devices) {
                    notes.push("The file will name disks, network adapters or GPUs of this PC.");
                }
            }
            Some(_) if commands => {
                notes.push("New commands wait for your OK and cannot run before.")
            }
            Some(_) => {}
        }
        notes
    }
}

impl SpikeApp {
    fn mine(&self) -> Mine {
        let on = |on: bool| if on { "on" } else { "off" };
        let refresh = format!("{}s", self.refresh_ms / 1000);
        let history = format!("{}m", self.history_minutes);
        let settings = Setting::ALL.map(|setting| {
            let value = match setting {
                Setting::Theme => self.theme_mode.pref_value(),
                Setting::ScrollBars => self.scroll_bars.pref_value(),
                Setting::Switcher => self.switcher.pref_value(),
                Setting::Refresh => &refresh,
                Setting::History => &history,
                Setting::ConfirmEnd => on(self.confirm_end_task),
                Setting::RestorePage => on(self.restore_last_page),
            };
            (setting, value.to_string())
        });
        Mine {
            layouts: self.layouts.clone(),
            colors: self.kept_colors(),
            shortcuts: self.shortcuts.clone(),
            settings: settings.into(),
        }
    }

    fn use_mine(&mut self, mine: Mine, cx: &mut Context<Self>) {
        self.key_edit = None;
        self.color_edit = None;
        self.layouts = mine.layouts;
        self.colors = mine.colors;
        self.shortcuts = mine.shortcuts;
        for (setting, value) in mine.settings {
            match setting {
                Setting::Theme => self.theme_mode = ThemeMode::from_pref(&value),
                Setting::ScrollBars => self.scroll_bars = ScrollBarMode::from_pref(&value),
                Setting::Switcher => self.switcher = SwitcherPosition::from_pref(&value),
                Setting::Refresh => {
                    self.refresh_ms = match value.as_str() {
                        "2s" => 2000,
                        "5s" => 5000,
                        _ => 1000,
                    };
                    self.refresh_interval
                        .store(self.refresh_ms, Ordering::Relaxed);
                    self.process_history
                        .configure(self.history_minutes, self.refresh_ms);
                }
                Setting::History => {
                    self.history_minutes = match value.as_str() {
                        "1m" => 1,
                        "2m" => 2,
                        "10m" => 10,
                        _ => 5,
                    };
                    self.process_history
                        .configure(self.history_minutes, self.refresh_ms);
                }
                Setting::ConfirmEnd => self.confirm_end_task = value == "on",
                Setting::RestorePage => self.restore_last_page = value == "on",
            }
        }
        self.after_layout_change();
        self.persist_preferences(cx);
        cx.notify();
    }

    fn share_dialog(&mut self) -> Option<&mut ShareDialog> {
        match &mut self.modal {
            ModalState::Share(dialog) => Some(dialog),
            _ => None,
        }
    }

    /// Let the person pick what to save to a file.
    pub(crate) fn export_setup(&mut self, cx: &mut Context<Self>) {
        let setup = Setup::of(&self.mine(), self.own_commands.all());
        let open = &self.layouts.active().id;
        let layouts = self.layouts.layouts();
        let open = layouts.iter().position(|layout| layout.id == *open);
        let dialog = ShareDialog::export(setup, open.unwrap_or(0));
        self.modal = ModalState::Share(Box::new(dialog));
        cx.notify();
    }

    /// Ask where to save what was picked, and save it.
    fn save_picked(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.share_dialog() else {
            return;
        };
        let Some(setup) = dialog.chosen() else {
            return;
        };
        let text = match setup.text() {
            Ok(text) => text,
            Err(error) => return self.show_notice(false, &format!("Not saved. {error}"), cx),
        };
        let what = setup.summary();
        // Windows opens the folder that was used last.
        let chosen = cx.prompt_for_new_path(Path::new(""), Some(&dialog.file_name()));
        cx.spawn(async move |this, cx| {
            let result = match chosen.await {
                Ok(Ok(Some(path))) => {
                    // The folder can be on a slow disk or another PC.
                    let saving = async move { save(&path, &text, &folder()) };
                    let saved = cx.background_executor().spawn(saving).await;
                    saved.map_err(|error| error.to_string())
                }
                Ok(Err(error)) => Err(error.to_string()),
                // The picks are still there.
                Ok(Ok(None)) | Err(_) => return,
            };
            let _ = this.update(cx, |this, cx| match result {
                Ok(path) => {
                    if this.share_dialog().is_some() {
                        this.modal = ModalState::None;
                    }
                    let text = format!("Saved as {}: {what}.", shown_name(&path));
                    this.show_notice(true, &text, cx);
                }
                Err(error) => {
                    this.show_long_notice(false, &format!("Not saved. {error}"), cx);
                }
            });
        })
        .detach();
    }

    /// Let the person choose a file, and then what they want from it.
    pub(crate) fn import_setup(&mut self, cx: &mut Context<Self>) {
        if self.customizing() {
            return self.show_notice(false, "Finish customizing first.", cx);
        }
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match chosen.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => path,
                    None => return,
                },
                Ok(Err(error)) => {
                    let message = format!("Windows could not show your files. {error}");
                    let _ = this.update(cx, |this, cx| this.show_notice(false, &message, cx));
                    return;
                }
                Ok(Ok(None)) | Err(_) => return,
            };
            let file = path.clone();
            let reading = async move { read_file(&file) };
            let found = cx.background_executor().spawn(reading).await;
            let _ = this.update(cx, |this, cx| this.show_file(&path, found, cx));
        })
        .detach();
    }

    fn show_file(&mut self, path: &Path, found: Found, cx: &mut Context<Self>) {
        if self.customizing() {
            return self.show_notice(false, "Finish customizing first.", cx);
        }
        let name = shown_name(path);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let present = self.present_refs();
        let setup = text_of(found).and_then(|text| {
            Setup::read(&text, &stem, &present, &self.own_commands)
                .map_err(|mistake| mistake.to_string())
        });
        match setup {
            Ok(setup) => {
                let dialog = ShareDialog::import(name, setup, &self.mine());
                self.modal = ModalState::Share(Box::new(dialog));
                cx.notify();
            }
            Err(reason) => {
                self.show_long_notice(false, &format!("{name} cannot be used. {reason}"), cx);
            }
        }
    }

    /// Take over what was picked from the file.
    fn import_picked(&mut self, cx: &mut Context<Self>) {
        let Some(setup) = self.share_dialog().and_then(|dialog| dialog.chosen()) else {
            return;
        };
        let what = setup.summary();
        let one_layout = setup.layouts.len() == 1;
        let (mine, present) = (self.mine(), self.present_refs());
        let added = setup.add_to(&mine, &mut self.own_commands, &self.layout_store, &present);
        let (next, undo) = match added {
            Ok(added) => added,
            Err(mistake) => {
                let message = format!("Nothing was imported. {mistake}");
                return self.show_long_notice(false, &message, cx);
            }
        };
        self.modal = ModalState::None;
        self.use_mine(next, cx);
        let mut text = format!("Imported {what}.");
        if one_layout {
            text.push_str(&format!(" {} is open now.", self.layouts.active().name));
        }
        match undo.commands.len() {
            0 => {}
            1 => text.push_str(" The command waits for your OK."),
            _ => text.push_str(" The commands wait for your OK."),
        }
        let offers = OutsideNotice {
            review: undo.commands.first().cloned(),
            import: true,
            ..OutsideNotice::default()
        };
        let commands = !undo.commands.is_empty();
        self.import_undo = Some(undo);
        self.show_outside_notice(true, &text, offers, cx);
        if commands {
            // Says so itself when it does not work.
            self.save_commands(cx);
        }
    }

    pub(crate) fn can_undo_import(&self) -> bool {
        let undo = self.import_undo.as_ref();
        !self.customizing() && undo.is_some_and(|undo| undo.take_back(&self.mine()).is_some())
    }

    pub(crate) fn undo_import(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        self.outside_notice = OutsideNotice::default();
        cx.notify();
        if self.customizing() {
            return;
        }
        let Some(undo) = self.import_undo.take() else {
            return;
        };
        let Some(before) = undo.take_back(&self.mine()) else {
            return;
        };
        // One that was approved by now belongs to the person.
        let waiting: Vec<&String> = undo
            .commands
            .iter()
            .filter(|id| {
                let command = self.own_commands.get(id);
                command.is_some_and(|command| command.approval == Approval::Waiting)
            })
            .collect();
        let any = !waiting.is_empty();
        for id in waiting {
            self.own_commands.delete(id);
        }
        self.use_mine(before, cx);
        self.show_notice(true, "The import was undone.", cx);
        if any {
            self.save_commands(cx);
        }
    }

    pub(crate) fn handle_share_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let Some(dialog) = self.share_dialog() else {
            return;
        };
        cx.notify();
        match keystroke.key.as_str() {
            "escape" => self.modal = ModalState::None,
            "tab" => dialog.step(!modifiers.shift),
            "down" => dialog.step(true),
            "up" => dialog.step(false),
            "right" | "left" => {
                if let Some(section) = dialog.section() {
                    dialog.open_section(section, keystroke.key == "right");
                }
            }
            "a" if modifiers.control && !modifiers.alt => dialog.toggle_all(),
            "space" => {
                let focus = dialog.focus;
                self.press_share(focus, cx);
            }
            "enter" => {
                let focus = match dialog.focus {
                    Focus::Cancel => Focus::Cancel,
                    _ => Focus::Done,
                };
                self.press_share(focus, cx);
            }
            _ => {}
        }
    }

    fn press_share(&mut self, focus: Focus, cx: &mut Context<Self>) {
        cx.notify();
        let Some(dialog) = self.share_dialog() else {
            return;
        };
        dialog.focus = focus;
        match focus {
            Focus::Section(section) => dialog.toggle_section(section),
            Focus::Pick(pick) => dialog.toggle(pick),
            Focus::Cancel => self.modal = ModalState::None,
            Focus::Done if dialog.file.is_some() => self.import_picked(cx),
            Focus::Done => self.save_picked(cx),
        }
    }

    /// One that takes longer to read.
    fn show_long_notice(&mut self, ok: bool, message: &str, cx: &mut Context<Self>) {
        self.show_outside_notice(ok, message, OutsideNotice::default(), cx);
    }
}

fn section_line(
    dialog: &ShareDialog,
    index: usize,
    section: Section,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let rows = dialog.rows(section);
    let open = dialog.open.contains(&section);
    let focused = dialog.focus == Focus::Section(section);
    let picked = dialog
        .usable(section)
        .filter(|pick| dialog.picked.contains(pick));
    let count = match (rows.len(), picked.count()) {
        (0, _) if section == Section::Commands => "You have none".to_string(),
        (0, _) => "Nothing changed yet".to_string(),
        (all, picked) => format!("{picked} of {all}"),
    };
    let line = div()
        .id(("share-section", index))
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .h(px(32.0))
        .px_2()
        .rounded_sm()
        .border_1()
        .border_color(rgb(if focused { ACCENT_LINE } else { 0x202020 }));
    let title = div()
        .flex_1()
        .font_weight(gpui::FontWeight::BOLD)
        .child(section.title());
    let count = div().text_xs().text_color(rgb(MUTED)).child(count);
    if rows.is_empty() {
        return line
            .text_color(rgb(DIM))
            .child(div().w(px(16.0)))
            .child(check_box(""))
            .child(title)
            .child(count)
            .into_any_element();
    }
    let mark = match dialog.picked_in(section) {
        Picked::None => "",
        Picked::Some => "–",
        Picked::All => "✓",
    };
    line.child(
        div()
            .id(("share-open", index))
            .w(px(16.0))
            .flex_shrink_0()
            .text_color(rgb(MUTED))
            .cursor_pointer()
            .aria_label(if open { "Close" } else { "Open" })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if let Some(dialog) = this.share_dialog() {
                        dialog.open_section(section, !open);
                    }
                    cx.notify();
                }),
            )
            .child(if open { "▾" } else { "▸" }),
    )
    .child(
        div()
            .id(("share-section-box", index))
            .cursor_pointer()
            .aria_label(section.title())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.press_share(Focus::Section(section), cx)),
            )
            .child(check_box(mark)),
    )
    .child(
        title
            .id(("share-section-title", index))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if let Some(dialog) = this.share_dialog() {
                        dialog.open_section(section, !open);
                    }
                    cx.notify();
                }),
            ),
    )
    .child(count)
    .into_any_element()
}

fn pick_line(
    dialog: &ShareDialog,
    index: usize,
    row: &Row,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let pick = row.pick;
    let on = dialog.picked.contains(&pick);
    let focused = dialog.focus == Focus::Pick(pick);
    let mut line = div()
        .id(("share-pick", index))
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .h(px(28.0))
        .pl(px(32.0))
        .pr_2()
        .rounded_sm()
        .border_1()
        .border_color(rgb(if focused { ACCENT_LINE } else { 0x202020 }))
        .text_color(rgb(if row.refused { DIM } else { TEXT }))
        .aria_label(format!("{}, {}", row.label, if on { "on" } else { "off" }));
    if !row.refused {
        line = line
            .cursor_pointer()
            .hover(|style| style.bg(rgb(0x26282b)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.press_share(Focus::Pick(pick), cx)),
            );
    }
    line.child(check_box(if on { "✓" } else { "" }))
        .child(
            div()
                .flex_shrink_0()
                .max_w(px(360.0))
                .truncate()
                .child(row.label.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_right()
                .text_xs()
                .text_color(rgb(if row.refused { WARNING } else { MUTED }))
                .child(row.about.clone()),
        )
        .children(row.color.map(|color| swatch(color, 16.0)))
        .into_any_element()
}

fn dialog_button(
    id: &'static str,
    label: &'static str,
    focused: bool,
    colors: (u32, u32),
    enabled: bool,
    focus: Focus,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let (background, text) = colors;
    let mut button = div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(px(30.0))
        .px_4()
        .rounded_md()
        .border_1()
        .border_color(rgb(if focused { ACCENT_LINE } else { 0x3a3a3a }))
        .bg(rgb(background))
        .text_color(rgb(text))
        .aria_label(label)
        .child(label);
    if enabled {
        button = button.cursor_pointer().on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| this.press_share(focus, cx)),
        );
    }
    button.into_any_element()
}

/// `room` is the height there is for it.
pub(crate) fn share_view(
    dialog: &ShareDialog,
    room: f32,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let (title, about, done) = match &dialog.file {
        None => (
            "Export".to_string(),
            "Pick what goes into the file. You can send it to others, or keep it for another PC.",
            "Export…",
        ),
        Some(file) => (
            format!("Import from {file}"),
            "Pick what you want from this file. Everything else stays as it is.",
            "Import",
        ),
    };
    let lines: Vec<AnyElement> = dialog
        .lines()
        .into_iter()
        .enumerate()
        .filter_map(|(index, line)| match line {
            Focus::Section(section) => Some(section_line(dialog, index, section, cx)),
            Focus::Pick(pick) => {
                let mut rows = dialog.sections.iter().flat_map(|(_, rows)| rows);
                let row = rows.find(|row| row.pick == pick)?;
                Some(pick_line(dialog, index, row, cx))
            }
            Focus::Cancel | Focus::Done => None,
        })
        .collect();
    let list = div()
        .id("share-list")
        .flex()
        .flex_col()
        .max_h(px((room - 260.0).max(120.0)))
        .overflow_y_scroll()
        .track_scroll(&dialog.scroll)
        .p_1()
        .children(lines);
    let list = div().rounded_md().bg(rgb(0x202020)).child(scroll_bars(
        "share-list-bar",
        list,
        Some(&dialog.scroll),
        None,
    ));
    let notes = dialog
        .notes()
        .into_iter()
        .map(|note| div().text_xs().text_color(rgb(WARNING)).child(note));
    let ready = dialog.chosen().is_some();
    let done_colors = if ready {
        (0x2f6fb0, ON_ACCENT)
    } else {
        (0x2c4f72, 0x8d9aa8)
    };
    let all = if dialog.all_picked() {
        "Pick nothing"
    } else {
        "Pick everything"
    };
    let buttons = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(flat_action_button(
            "share-all",
            all,
            true,
            cx.listener(|this, _, _, cx| {
                if let Some(dialog) = this.share_dialog() {
                    dialog.toggle_all();
                }
                cx.notify();
            }),
        ))
        .child(div().flex_1())
        .child(dialog_button(
            "share-cancel",
            "Cancel",
            dialog.focus == Focus::Cancel,
            (0x303030, TEXT),
            true,
            Focus::Cancel,
            cx,
        ))
        .child(dialog_button(
            "share-done",
            done,
            dialog.focus == Focus::Done,
            done_colors,
            ready,
            Focus::Done,
            cx,
        ));
    div()
        .id("share-dialog")
        .occlude()
        .flex()
        .flex_col()
        .gap_3()
        .w(px(CARD_WIDTH))
        .max_h(px(room))
        .p_5()
        .rounded_lg()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x2b2b2b))
        .child(
            div()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .truncate()
                .child(title),
        )
        .child(div().text_color(rgb(MUTED)).child(about))
        .child(list)
        .children(notes)
        .child(buttons)
        .into_any_element()
}

/// The row in Settings > Layouts.
pub(crate) fn share_row(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> AnyElement {
    let buttons = div()
        .flex()
        .flex_row()
        .gap_2()
        .children(app.can_undo_import().then(|| {
            flat_action_button(
                "settings-undo-import",
                "Undo last import",
                true,
                cx.listener(|this, _, _, cx| this.undo_import(cx)),
            )
        }))
        .child(flat_action_button(
            "settings-export",
            "Export…",
            true,
            cx.listener(|this, _, _, cx| this.export_setup(cx)),
        ))
        .child(flat_action_button(
            "settings-import",
            "Import…",
            true,
            cx.listener(|this, _, _, cx| this.import_setup(cx)),
        ));
    settings_row(
        "Export and import",
        "Save layouts, colors, shortcuts, commands and settings to a file, or take them from one. You pick what.",
        buttons.into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_store::tests::Folder;
    use tm_core::{ColorPart, LayoutSet};

    #[test]
    fn a_file_with_one_layout_is_named_after_it() {
        assert_eq!(file_name("Gaming"), "oxet-gaming.json");
        assert_eq!(file_name("  My: small/one? "), "oxet-my-small-one.json");
        assert_eq!(file_name("Büro 2"), "oxet-b-ro-2.json");
        assert_eq!(file_name("ჩემი"), "oxet-layout.json");
        let mut dialog = export();
        assert_eq!(dialog.file_name(), "oxet-gaming.json");
        dialog.toggle(Pick::Setting(Setting::Theme));
        assert_eq!(dialog.file_name(), "oxet-setup.json");
    }

    #[test]
    fn a_saved_file_always_ends_in_json_and_replaces_nothing_unasked() {
        let folder = Folder::new("share-ending");
        let path = |name: &str| folder.0.join(name);
        let own = path("own");
        std::fs::create_dir_all(&own).unwrap();
        // Windows asked before it returned the name of a file that exists.
        std::fs::write(path("a.json"), "old").unwrap();
        assert_eq!(save(&path("a.json"), "new", &own).unwrap(), path("a.json"));
        assert_eq!(std::fs::read_to_string(path("a.json")).unwrap(), "new");
        // It did not ask about names with an ending that Oxet adds.
        assert_eq!(save(&path("a"), "x", &own).unwrap(), path("a-2.json"));
        assert_eq!(save(&path("v1.2"), "x", &own).unwrap(), path("v1.2.json"));
        assert_eq!(save(&path("B.JSON"), "x", &own).unwrap(), path("B.JSON"));
        assert_eq!(std::fs::read_to_string(path("a.json")).unwrap(), "new");
    }

    #[test]
    fn oxets_own_files_are_never_replaced() {
        let folder = Folder::new("share-own");
        let layouts = folder.0.join("layouts");
        std::fs::create_dir_all(&layouts).unwrap();
        for path in [layouts.join("full.json"), folder.0.join("settings.json")] {
            std::fs::write(&path, "mine").unwrap();
            let refused = save(&path, "x", &folder.0).unwrap_err().to_string();
            assert!(refused.contains("Choose another folder"), "{refused}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
        }
    }

    fn mine() -> Mine {
        let settings = Setting::ALL.map(|setting| (setting, setting.values()[0].to_string()));
        let mut mine = Mine {
            layouts: LayoutSet::built_ins(),
            colors: Default::default(),
            shortcuts: Default::default(),
            settings: settings.into(),
        };
        mine.colors.set(false, ColorPart::Accent, Some(0x0011_2233));
        mine.colors.set(false, ColorPart::Text, Some(0x0011_2233));
        mine
    }

    /// With Gaming open.
    fn export() -> ShareDialog {
        let layouts = LayoutSet::built_ins();
        let gaming = layouts.layouts().iter();
        let gaming = gaming.map(|layout| layout.name.as_str());
        let gaming = gaming.clone().position(|name| name == "Gaming").unwrap();
        ShareDialog::export(Setup::of(&mine(), &[]), gaming)
    }

    #[test]
    fn an_export_starts_with_only_the_open_layout() {
        let mut dialog = export();
        let setup = dialog.chosen().unwrap();
        assert_eq!(setup.summary(), "1 layout");
        assert_eq!(setup.layouts[0].name, "Gaming");
        assert_eq!(dialog.picked_in(Section::Layouts), Picked::Some);
        dialog.toggle_section(Section::Layouts);
        assert_eq!(dialog.chosen().unwrap().layouts.len(), 3);
        dialog.toggle_section(Section::Layouts);
        assert!(dialog.chosen().is_none(), "nothing to save");
        dialog.toggle_section(Section::DarkColors);
        dialog.toggle(Pick::Color(false, ColorPart::Text));
        assert_eq!(dialog.chosen().unwrap().summary(), "1 color");
        dialog.toggle_all();
        assert!(dialog.all_picked());
        assert_eq!(
            dialog.chosen().unwrap().summary(),
            "3 layouts, 2 colors and 7 settings"
        );
        dialog.toggle_all();
        assert!(dialog.picked.is_empty());
    }

    #[test]
    fn the_keyboard_reaches_everything_that_can_be_picked() {
        let mut dialog = export();
        dialog.step(true);
        let layouts = Focus::Section(Section::Layouts);
        assert!(dialog.focus == layouts, "from the last button to the top");
        dialog.step(true);
        assert_eq!(dialog.focus, Focus::Pick(Pick::Layout(0)));
        dialog.open_section(Section::Layouts, false);
        assert_eq!(dialog.focus, layouts);
        // Light colors, shortcuts and commands have nothing to pick.
        let rest = [Section::DarkColors, Section::Settings].map(Focus::Section);
        for next in rest
            .into_iter()
            .chain([Focus::Cancel, Focus::Done, layouts])
        {
            dialog.step(true);
            assert_eq!(dialog.focus, next);
        }
        dialog.step(false);
        assert_eq!(dialog.focus, Focus::Done);
        dialog.open_section(Section::Commands, true);
        assert!(!dialog.open.contains(&Section::Commands));
    }

    #[test]
    fn an_import_starts_with_everything_that_can_be_used() {
        let folder = Folder::new("share-import");
        let store = crate::command_store::CommandStore::load(folder.0.join("commands.json"));
        let text = r##"{ "theme": "light", "colors": { "dark": { "accent": "#ff0000" } },
            "commands": [{ "name": "Far", "program": "\\\\server\\a.exe" }] }"##;
        let setup = Setup::read(text, "x", &[], &store).unwrap();
        let mut dialog = ShareDialog::import("x.json".to_string(), setup, &mine());
        assert_eq!(dialog.focus, Focus::Cancel);
        assert!(dialog.all_picked());
        let picked = dialog.chosen().unwrap();
        assert_eq!(picked.summary(), "1 color and 1 setting");
        assert_eq!(dialog.sections.len(), 3, "only what is in the file");
        dialog.toggle_section(Section::Commands);
        assert_eq!(dialog.chosen().unwrap(), picked);
        assert!(!dialog.stops().contains(&Focus::Pick(Pick::Command(0))));
    }

    #[test]
    fn it_says_what_a_file_would_tell_others() {
        let mut dialog = export();
        assert!(dialog.notes().is_empty());
        dialog.picked.insert(Pick::Devices);
        dialog.picked.insert(Pick::Command(0));
        let notes = dialog.notes().join(" ");
        assert!(
            notes.contains("user name") && notes.contains("GPUs"),
            "{notes}"
        );
    }
}
