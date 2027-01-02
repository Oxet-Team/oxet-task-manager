//! Changes made outside Oxet, by a person or an AI tool, to the files Oxet
//! keeps its layouts, commands and theme in. Off until the person turns it on.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flume::{Receiver, Sender};
use gpui::{
    AnyElement, Axis, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tm_core::{
    Approval, COMMAND_AREAS, DeviceRef, Layout, LayoutSet, Touched, device_aliases, own_part_id,
};

use crate::command_dialog::CommandDraft;
use crate::command_store::CommandStore;
use crate::format::Mistake;
use crate::layout_store::{LayoutStore, LegacyTable, SharedSettings, write_safely};
use crate::own_commands::row_button;
use crate::scroll_bar::scroll_area;
use crate::settings_store::{Chosen, SettingsStore};
use crate::skill::skill_rows;
use crate::theme::rgb;
use crate::watch::Watcher;
use crate::{
    DIM, MUTED, ModalState, SpikeApp, TEXT, UiPrefs, accent_button, flat_action_button,
    flat_button, format_started_time, menu_button, settings_row,
};

/// Changes that can be taken back one by one. Everything before that can
/// still be restored from the copy.
const MAX_STEPS: usize = 20;
/// Changes that follow each other within this time belong together. Only the
/// first one makes a new copy of the layouts.
const ROUND_SECONDS: u64 = 60 * 60;
/// How soon to look again while the person is busy.
const LATER: Duration = Duration::from_millis(500);

/// When the copy in `before-change` was made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Backup {
    /// Seconds since 1970.
    pub at: u64,
    /// When something was last changed outside.
    pub last: u64,
}

/// Whether a change now is the first of a new round.
fn starts_round(backup: Option<&Backup>, now: u64) -> bool {
    backup.is_none_or(|backup| !(backup.last..=backup.last + ROUND_SECONDS).contains(&now))
}

fn seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// Seconds since 1970 as the person's own date and time.
fn local_time(seconds: u64) -> String {
    format_started_time((seconds + 11_644_473_600) * 10_000_000)
}

/// What Oxet's files said when it last saved them. Compared at the start, so
/// that changes made while Oxet was closed are found too.
#[derive(Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Kept {
    version: u32,
    pub layouts: BTreeMap<String, String>,
    pub settings: Option<String>,
    pub commands: Option<String>,
}

impl Kept {
    fn path() -> PathBuf {
        folder().join("last-saved.json")
    }

    pub(crate) fn load() -> Option<Self> {
        let text = std::fs::read_to_string(Self::path()).ok()?;
        let kept: Self = serde_json::from_str(&text).ok()?;
        (kept.version == 1).then_some(kept)
    }
}

/// One change from outside.
struct Step {
    layouts: Touched,
    before: Chosen,
    after: Chosen,
}

impl Step {
    fn new(before: (&LayoutSet, &Chosen), after: (&LayoutSet, &Chosen)) -> Self {
        Self {
            layouts: Touched::between(before.0, after.0),
            before: before.1.clone(),
            after: after.1.clone(),
        }
    }
}

/// A choice without a change to it. `None` if it is something else by now.
pub(crate) fn take_back<T: Clone + PartialEq>(now: &T, before: &T, after: &T) -> Option<T> {
    if before == after {
        Some(now.clone())
    } else {
        (now == after).then(|| before.clone())
    }
}

pub(crate) struct OutsideChanges {
    /// Exists while the switch is on. Without it, there is no thread.
    watcher: Option<Watcher>,
    /// Windows error, when watching did not work.
    pub error: Option<u32>,
    changes: Sender<()>,
    steps: Vec<Step>,
    /// Look again soon, because the person was busy.
    later: bool,
    /// Devices in `this-pc.json`.
    devices: Vec<DeviceRef>,
    /// What `last-saved.json` says.
    kept: Kept,
}

impl OutsideChanges {
    pub(crate) fn new() -> (Self, Receiver<()>) {
        let (changes, received) = flume::unbounded();
        let outside = Self {
            watcher: None,
            error: None,
            changes,
            steps: Vec::new(),
            later: false,
            devices: Vec::new(),
            kept: Kept::default(),
        };
        (outside, received)
    }

    pub(crate) fn watch(&mut self, on: bool, folder: &Path) {
        self.error = None;
        if !on {
            self.watcher = None;
            self.devices.clear();
            self.kept = Kept::default();
        } else if self.watcher.is_none() {
            let _ = std::fs::create_dir_all(folder.join("layouts"));
            match Watcher::start(folder, self.changes.clone()) {
                Ok(watcher) => self.watcher = Some(watcher),
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn record(&mut self, step: Step) {
        self.steps.push(step);
        if self.steps.len() > MAX_STEPS {
            self.steps.remove(0);
        }
    }

    /// How things would be without the last change. `None` when there is
    /// none, or when the person has changed the same thing since.
    fn without_last(&self, layouts: &LayoutSet, now: &Chosen) -> Option<(LayoutSet, Chosen)> {
        let step = self.steps.last()?;
        let (before, after) = (&step.before, &step.after);
        let chosen = Chosen {
            theme: take_back(&now.theme, &before.theme, &after.theme)?,
            colors: take_back(&now.colors, &before.colors, &after.colors)?,
            shortcuts: take_back(&now.shortcuts, &before.shortcuts, &after.shortcuts)?,
        };
        Some((step.layouts.take_back(layouts)?, chosen))
    }

    pub(crate) fn can_undo(&self, layouts: &LayoutSet, now: &Chosen) -> bool {
        self.without_last(layouts, now).is_some()
    }
}

/// What was found in the files, for the person and for the tool.
#[derive(Debug, Default)]
struct Report {
    /// Names of layouts.
    changed: Vec<String>,
    new: Vec<String>,
    /// The person changed these too, so theirs stayed.
    kept: Vec<String>,
    deleted: Vec<String>,
    opened: Option<String>,
    theme: bool,
    colors: bool,
    shortcuts: bool,
    /// ID and name of commands that wait for an OK, the newest first.
    waiting: Vec<(String, String)>,
    mistakes: Vec<(String, Mistake)>,
}

fn list(names: &[String]) -> String {
    match names {
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        names => format!("{} layouts", names.len()),
    }
}

impl Report {
    fn is_empty(&self) -> bool {
        self.text().is_empty()
    }

    /// Whether the person sees something else now, which can be undone.
    fn changes(&self) -> bool {
        self.theme
            || self.colors
            || self.shortcuts
            || self.opened.is_some()
            || !self.changed.is_empty()
            || !self.new.is_empty()
    }

    fn text(&self) -> String {
        let were = |names: &[String]| if names.len() == 1 { "was" } else { "were" };
        let mut said = Vec::new();
        for (file, mistake) in self.mistakes.iter().take(1) {
            let more = match self.mistakes.len() - 1 {
                0 => String::new(),
                1 => " One more file has a mistake.".to_string(),
                count => format!(" {count} more files have mistakes."),
            };
            said.push(format!("{file} was not used. {mistake}{more}"));
        }
        if !self.changed.is_empty() {
            let (names, were) = (list(&self.changed), were(&self.changed));
            said.push(format!("{names} {were} changed outside Oxet."));
        }
        if !self.new.is_empty() {
            let (names, were) = (list(&self.new), were(&self.new));
            said.push(format!("{names} {were} added outside Oxet."));
        }
        if let Some(name) = &self.opened {
            said.push(format!("{name} was opened from outside Oxet."));
        }
        if self.theme {
            said.push("The theme was changed outside Oxet.".to_string());
        }
        if self.colors {
            said.push("Colors were changed outside Oxet.".to_string());
        }
        if self.shortcuts {
            said.push("Keyboard shortcuts were changed outside Oxet.".to_string());
        }
        if !self.kept.is_empty() {
            said.push(format!(
                "{} changed in Oxet and outside at the same time. What you did stays.",
                list(&self.kept)
            ));
        }
        if !self.deleted.is_empty() {
            said.push(format!(
                "The file of {} is back. Layouts are only deleted in Oxet.",
                list(&self.deleted)
            ));
        }
        match self.waiting.as_slice() {
            [] => {}
            [(_, name)] => said.push(format!("A command is waiting for your OK: {name}")),
            commands => said.push(format!(
                "{} commands are waiting for your OK.",
                commands.len()
            )),
        }
        said.join(" ")
    }

    fn offers(&self) -> OutsideNotice {
        OutsideNotice {
            undo: self.changes(),
            review: self.waiting.first().map(|(id, _)| id.clone()),
            import: false,
        }
    }

    /// Nothing is changed without a copy to go back to.
    fn without_copy(self) -> Self {
        Self {
            mistakes: vec![(
                "The change".to_string(),
                Mistake::new("Oxet could not keep a copy of the layouts first."),
            )],
            waiting: self.waiting,
            ..Self::default()
        }
    }

    /// `last-change.json`, where a tool can read how it went.
    fn json(&self, at: &str) -> Value {
        let mistakes: Vec<Value> = self
            .mistakes
            .iter()
            .map(|(file, mistake)| {
                json!({ "file": file, "line": mistake.line, "message": mistake.message })
            })
            .collect();
        let waiting: Vec<&String> = self.waiting.iter().map(|(_, name)| name).collect();
        json!({
            "time": at,
            "ok": self.mistakes.is_empty() && self.kept.is_empty(),
            "message": self.text(),
            "changed": self.changed,
            "new": self.new,
            "waiting_for_ok": waiting,
            "mistakes": mistakes,
        })
    }
}

/// What the files say now, on top of what Oxet shows.
struct Seen {
    layouts: LayoutSet,
    chosen: Chosen,
    report: Report,
    /// Someone is still writing one of the files.
    busy: bool,
}

fn look(
    (store, settings, commands): (&mut LayoutStore, &mut SettingsStore, &mut CommandStore),
    layouts: &LayoutSet,
    now: &Chosen,
    present: &[DeviceRef],
) -> Seen {
    let found = store.outside(layouts, present);
    let mut seen = Seen {
        layouts: layouts.clone(),
        chosen: now.clone(),
        busy: found.busy,
        report: Report {
            kept: found.kept,
            deleted: found.deleted,
            mistakes: found.mistakes,
            ..Report::default()
        },
    };
    let report = &mut seen.report;
    for layout in found.layouts {
        match layouts.layouts().iter().find(|known| known.id == layout.id) {
            Some(known) if *known == layout => continue,
            Some(_) => report.changed.push(layout.name.clone()),
            None => report.new.push(layout.name.clone()),
        }
        seen.layouts.restore(layout);
    }
    match settings.outside(&seen.layouts, now) {
        None => {}
        Some(Err(mistake)) => report.mistakes.push(("settings.json".to_string(), mistake)),
        Some(Ok(found)) => {
            report.theme = found.chosen.theme != now.theme;
            report.colors = found.chosen.colors != now.colors;
            report.shortcuts = found.chosen.shortcuts != now.shortcuts;
            seen.chosen = found.chosen;
            if let Some(open) = found.open_layout
                && open != layouts.active().id
            {
                seen.layouts.switch(&open);
                report.opened = Some(seen.layouts.active().name.clone());
            }
        }
    }
    let found = commands.outside();
    seen.busy |= found.busy;
    if let Some(mistake) = found.mistake {
        report.mistakes.push(("commands.json".to_string(), mistake));
    }
    if !found.waiting.is_empty() || !report.is_empty() {
        // Also the ones from before, because this notice takes the place of
        // the one that told about them.
        report.waiting = waiting(commands, &found.waiting);
    }
    seen
}

/// ID and name of all commands that wait for an OK, the last added first.
fn waiting(commands: &CommandStore, first: &[String]) -> Vec<(String, String)> {
    let mut waiting: Vec<(String, String)> = commands
        .all()
        .iter()
        .rev()
        .filter(|command| command.approval == Approval::Waiting)
        .map(|command| (command.id.clone(), command.name.clone()))
        .collect();
    waiting.sort_by_key(|(id, _)| !first.contains(id));
    waiting
}

/// Buttons in the notice about a change from outside.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct OutsideNotice {
    pub undo: bool,
    /// ID of the command to look at.
    pub review: Option<String>,
    /// Undo what was imported.
    pub import: bool,
}

/// Where Oxet keeps its files.
pub(crate) fn folder() -> PathBuf {
    UiPrefs::path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

fn backup_folder() -> PathBuf {
    folder().join("before-change")
}

/// Keep the layouts as they are now, in place of the last copy.
fn save_backup(folder: &Path, layouts: &LayoutSet) -> std::io::Result<()> {
    let mut store = LayoutStore::new(folder.to_path_buf());
    // Reading first lets it remove layouts that are not in the new copy.
    store.load(&[], "", &LegacyTable::default(), &SharedSettings::default());
    store.save(layouts, true)
}

/// Layouts of the copy that are different or gone now.
fn changed_since(folder: &Path, now: &LayoutSet) -> Vec<Layout> {
    if !folder.is_dir() {
        return Vec::new();
    }
    let mut store = LayoutStore::new(folder.to_path_buf());
    let copy = store.load(&[], "", &LegacyTable::default(), &SharedSettings::default());
    copy.set
        .layouts()
        .iter()
        .filter(|layout| !now.layouts().contains(layout))
        .cloned()
        .collect()
}

fn write_json(name: &str, value: &Value) {
    // Only information for others, so there is nothing to do if it fails.
    if let Ok(text) = serde_json::to_string_pretty(value) {
        let _ = write_safely(&folder().join(name), text);
    }
}

fn this_pc(present: &[DeviceRef]) -> Value {
    let devices: Vec<Value> = device_aliases(present)
        .into_iter()
        .map(|(name, device)| {
            let kind = device.kind.id();
            json!({ "name": name, "kind": kind, "left_out_at_first": device.extra })
        })
        .collect();
    json!({ "about": "Written by Oxet. Layouts can use these names.", "devices": devices })
}

impl SpikeApp {
    /// Look at the files, and show what changed. While the person is busy,
    /// this waits, so that nothing moves under the pointer.
    pub(crate) fn look_outside(&mut self, cx: &mut Context<Self>) {
        if !self.load_outside || self.snapshot.is_none() {
            // The first reading says which devices there are.
            return;
        }
        if self.customizing() || self.has_something_open() {
            return self.look_later(cx);
        }
        let present = self.present_refs();
        let chosen = self.chosen();
        let seen = look(
            (
                &mut self.layout_store,
                &mut self.settings_store,
                &mut self.own_commands,
            ),
            &self.layouts,
            &chosen,
            &present,
        );
        if seen.busy {
            self.look_later(cx);
        }
        let mut report = seen.report;
        // Something may have waited for this look.
        let saved = self.own_commands.save();
        if report.is_empty() {
            // Texts that say the same in other words are remembered too.
            return self.keep_texts();
        }
        let now = seconds_now();
        if report.changes() {
            if starts_round(self.backup.as_ref(), now) {
                if save_backup(&backup_folder(), &self.layouts).is_err() {
                    report = report.without_copy();
                } else {
                    self.backup = Some(Backup { at: now, last: now });
                }
            } else if let Some(backup) = &mut self.backup {
                backup.last = now;
            }
        }
        if report.changes() {
            let before = (&self.layouts, &chosen);
            self.outside
                .record(Step::new(before, (&seen.layouts, &seen.chosen)));
            self.layouts = seen.layouts;
            self.theme_mode = seen.chosen.theme;
            self.colors = seen.chosen.colors;
            self.shortcuts = seen.chosen.shortcuts;
            self.after_layout_change();
        }
        write_json("last-change.json", &report.json(&local_time(now)));
        let (ok, offers) = (report.mistakes.is_empty(), report.offers());
        self.show_outside_notice(ok, &report.text(), offers, cx);
        if saved.is_err() {
            self.save_commands(cx); // Says so.
        }
        // Writes the full form of what changed.
        self.persist_preferences(cx);
    }

    pub(crate) fn look_later(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.outside.later, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LATER).await;
            let _ = this.update(cx, |this, cx| {
                this.outside.later = false;
                this.look_outside(cx);
            });
        })
        .detach();
    }

    /// Remember what the files say, for the next start.
    pub(crate) fn keep_texts(&mut self) {
        if !self.load_outside {
            return;
        }
        let kept = Kept {
            version: 1,
            layouts: self.layout_store.texts(),
            settings: self.settings_store.file.text().map(str::to_string),
            commands: self.own_commands.file.text().map(str::to_string),
        };
        if kept != self.outside.kept
            && let Ok(text) = serde_json::to_string(&kept)
            && write_safely(&Kept::path(), text).is_ok()
        {
            self.outside.kept = kept;
        }
    }

    /// Tell others which devices this PC has, when that changed.
    pub(crate) fn describe_devices(&mut self) {
        if !self.load_outside {
            return;
        }
        let present = self.present_refs();
        if present != self.outside.devices {
            write_json("this-pc.json", &this_pc(&present));
            self.outside.devices = present;
        }
    }

    /// Changes made while Oxet was closed show up with the first reading.
    pub(crate) fn first_look(&mut self, cx: &mut Context<Self>) {
        self.look_outside(cx);
    }

    pub(crate) fn set_load_outside(&mut self, on: bool, cx: &mut Context<Self>) {
        self.load_outside = on;
        self.layout_store.shared = on;
        self.settings_store.file.shared = on;
        self.own_commands.file.shared = on;
        self.outside.watch(on, &folder());
        if on {
            self.describe_devices();
            self.look_outside(cx);
        } else {
            // They would be out of date the next time.
            for name in ["last-saved.json", "this-pc.json", "last-change.json"] {
                let _ = std::fs::remove_file(folder().join(name));
            }
        }
        self.persist_preferences(cx);
        cx.notify();
    }

    fn has_something_open(&self) -> bool {
        !matches!(self.modal, ModalState::None)
            || self.menu.is_some()
            || self.switcher_menu.is_some()
            || self.popup_open()
            || self.key_edit.is_some()
            || self.color_edit.is_some()
            || self.resizing.is_some()
            || self.preview_resizing.is_some()
    }

    pub(crate) fn undo_outside(&mut self, cx: &mut Context<Self>) {
        let shown = self.notice.take().is_some();
        let offered = std::mem::take(&mut self.outside_notice);
        if self.customizing() {
            // Customize mode has undo steps of its own.
            return cx.notify();
        }
        if let Some((layouts, chosen)) = self.outside.without_last(&self.layouts, &self.chosen()) {
            self.outside.steps.pop();
            self.layouts = layouts;
            self.theme_mode = chosen.theme;
            self.colors = chosen.colors;
            self.shortcuts = chosen.shortcuts;
            self.after_layout_change();
            self.persist_preferences(cx);
        }
        if shown && let Some(id) = offered.review {
            // Undo is not an answer to the command, so that offer stays.
            let report = Report {
                waiting: waiting(&self.own_commands, &[id]),
                ..Report::default()
            };
            if !report.is_empty() {
                self.show_outside_notice(true, &report.text(), report.offers(), cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn review_command(&mut self, id: &str, cx: &mut Context<Self>) {
        self.notice = None;
        self.outside_notice = OutsideNotice::default();
        let Some(command) = self.own_commands.get(id) else {
            return;
        };
        if command.approval == Approval::Waiting {
            let draft = CommandDraft::review(command, self.command_target());
            self.modal = ModalState::Command(Box::new(draft));
        }
        cx.notify();
    }

    /// Whether the open layout already has a place for a command.
    pub(crate) fn is_placed(&self, id: &str) -> bool {
        let part = own_part_id(id);
        let content = &self.layouts.active().content;
        COMMAND_AREAS
            .into_iter()
            .any(|area| content.parts(area).contains(&part))
    }

    fn open_restore(&mut self, cx: &mut Context<Self>) {
        let layouts = changed_since(&backup_folder(), &self.layouts);
        self.modal = ModalState::RestoreLayouts(layouts);
        cx.notify();
    }

    pub(crate) fn restore_layouts(&mut self, chosen: Vec<Layout>, cx: &mut Context<Self>) {
        self.modal = ModalState::None;
        let notice = match chosen.as_slice() {
            [] => return cx.notify(),
            [layout] => format!("{} restored.", layout.name),
            layouts => format!("{} layouts restored.", layouts.len()),
        };
        self.quick_edit(&notice, cx, |layouts| {
            for layout in chosen {
                layouts.restore(layout);
            }
            Ok(())
        });
    }
}

fn waiting_rows(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Option<AnyElement> {
    let mut list = div().flex().flex_col().rounded_md().bg(rgb(0x202020));
    let mut any = false;
    for (index, command) in app.own_commands.all().iter().enumerate() {
        if command.approval != Approval::Waiting {
            continue;
        }
        any = true;
        let id = command.id.clone();
        list = list.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .child(command.name.clone()),
                )
                .child(row_button(
                    "command-review",
                    index,
                    "Look at it",
                    move |this, cx| this.review_command(&id, cx),
                    cx,
                )),
        );
    }
    any.then(|| {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .py_4()
            .child(div().text_color(rgb(TEXT)).child("Waiting for your OK"))
            .child(list)
            .into_any_element()
    })
}

/// Rows for Settings > Files and AI tools.
pub(crate) fn outside_settings(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let on = app.load_outside;
    let about = match app.outside.error {
        Some(_) => "Oxet could not watch its files. Turn this off and on again to try once more.",
        None => {
            "Layouts are files that you or an AI tool can edit. Changes show up at once, and you can undo them. Commands wait for your OK."
        }
    };
    let mut control = div().flex().flex_row().items_center().gap_2();
    if let Some(error) = app.outside.error {
        control = control.child(
            div()
                .text_xs()
                .text_color(rgb(DIM))
                .child(format!("Windows error {error}")),
        );
    }
    let control = control
        .child(flat_action_button(
            "outside-folder",
            "Open the folder",
            true,
            cx.listener(|_, _, _, cx| {
                let folder = folder().join("layouts");
                let _ = std::fs::create_dir_all(&folder);
                cx.open_with_system(&folder);
            }),
        ))
        .child(flat_button(
            "outside-load",
            if on { "On" } else { "Off" },
            on,
            cx.listener(move |this, _, _, cx| this.set_load_outside(!on, cx)),
        ));
    let mut rows = vec![settings_row(
        "Load changes made outside Oxet",
        about,
        control.into_any_element(),
    )];
    rows.extend(skill_rows(app, cx));
    // What was changed stays within reach after turning it off.
    rows.extend(waiting_rows(app, cx));
    if let Some(backup) = &app.backup {
        let undo = app.outside.can_undo(&app.layouts, &app.chosen());
        let control = div()
            .flex()
            .flex_row()
            .gap_2()
            .children(undo.then(|| {
                flat_action_button(
                    "outside-undo",
                    "Undo last change",
                    true,
                    cx.listener(|this, _, _, cx| this.undo_outside(cx)),
                )
            }))
            .child(flat_action_button(
                "outside-restore",
                "Restore layouts…",
                true,
                cx.listener(|this, _, _, cx| this.open_restore(cx)),
            ));
        rows.push(settings_row(
            "Changes from outside",
            &format!(
                "Oxet kept your layouts as they were before the changes of {}.",
                local_time(backup.at)
            ),
            control.into_any_element(),
        ));
    }
    rows
}

pub(crate) fn restore_dialog(layouts: &[Layout], cx: &mut Context<SpikeApp>) -> AnyElement {
    let mut list = div()
        .id("restore-list")
        .flex()
        .flex_col()
        .max_h(px(260.0))
        .overflow_y_scroll()
        .rounded_md()
        .bg(rgb(0x1f1f1f));
    for (index, layout) in layouts.iter().enumerate() {
        let chosen = layout.clone();
        list = list.child(
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .child(layout.name.clone()),
                )
                .child(row_button(
                    "restore-layout",
                    index,
                    "Restore",
                    move |this, cx| this.restore_layouts(vec![chosen.clone()], cx),
                    cx,
                )),
        );
    }
    let text = if layouts.is_empty() {
        "Every layout is as it was before."
    } else {
        "These are different now, or gone. Restoring one also takes back your own changes to it since then. You can undo it."
    };
    let all = layouts.to_vec();
    div()
        .id("restore-dialog")
        .occlude()
        .flex()
        .flex_col()
        .gap_4()
        .w(px(480.0))
        .p_5()
        .rounded_lg()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x2b2b2b))
        .child(
            div()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .child("Restore layouts"),
        )
        .child(div().text_color(rgb(MUTED)).child(text))
        .children(
            (!layouts.is_empty()).then(|| scroll_area("restore-list-bar", Axis::Vertical, list)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(menu_button(
                    "restore-cancel",
                    "Close",
                    cx.listener(|this, _, _, cx| {
                        this.modal = ModalState::None;
                        cx.notify();
                    }),
                ))
                .children((!layouts.is_empty()).then(|| {
                    accent_button(
                        "restore-all",
                        "Restore all",
                        cx.listener(move |this, _, _, cx| this.restore_layouts(all.clone(), cx)),
                    )
                })),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThemeMode;
    use crate::command_store::tests::Folder;
    use tm_core::{Area, Colors, Shortcuts};

    struct Files {
        folder: Folder,
        layouts: LayoutStore,
        settings: SettingsStore,
        commands: CommandStore,
        set: LayoutSet,
        chosen: Chosen,
        changes: OutsideChanges,
    }

    impl Files {
        fn new(name: &str) -> Self {
            let folder = Folder::new(name);
            let mut files = Self {
                layouts: LayoutStore::new(folder.0.join("layouts")),
                settings: SettingsStore::new(folder.0.join("settings.json")),
                commands: CommandStore::load(folder.0.join("commands.json")),
                set: LayoutSet::built_ins(),
                chosen: Chosen {
                    theme: ThemeMode::Dark,
                    colors: Colors::default(),
                    shortcuts: Shortcuts::default(),
                },
                changes: OutsideChanges::new().0,
                folder,
            };
            files.layouts.shared = true;
            files.settings.file.shared = true;
            files.commands.file.shared = true;
            files.save();
            files
        }

        fn save(&mut self) {
            self.layouts.save(&self.set, true).unwrap();
            self.settings.save(&self.chosen, &self.set).unwrap();
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.folder.0.join(name), text).unwrap();
        }

        /// Like [`SpikeApp::look_outside`], without a window.
        fn look(&mut self) -> Report {
            let files = (&mut self.layouts, &mut self.settings, &mut self.commands);
            let seen = look(files, &self.set, &self.chosen, &[]);
            if seen.report.changes() {
                let step = Step::new((&self.set, &self.chosen), (&seen.layouts, &seen.chosen));
                self.changes.record(step);
                (self.set, self.chosen) = (seen.layouts, seen.chosen);
            }
            self.save();
            seen.report
        }

        fn undo(&mut self) -> bool {
            let Some(before) = self.changes.without_last(&self.set, &self.chosen) else {
                return false;
            };
            self.changes.steps.pop();
            (self.set, self.chosen) = before;
            self.save();
            true
        }
    }

    #[test]
    fn changes_of_one_moment_are_one_notice_and_one_undo_step() {
        let mut files = Files::new("one-step");
        assert!(files.look().is_empty());
        let before = files.set.clone();
        files.write(
            "layouts/gaming.json",
            r#"{ "content": { "columns": ["name", "gpu"] } }"#,
        );
        files.write("layouts/stream.json", r#"{ "name": "Stream" }"#);
        files.write(
            "settings.json",
            r#"{ "theme": "light", "open_layout": "stream" }"#,
        );
        let report = files.look();
        assert_eq!(
            report.text(),
            "Gaming was changed outside Oxet. Stream was added outside Oxet. Stream was opened from outside Oxet. The theme was changed outside Oxet."
        );
        assert_eq!(report.json("now")["ok"], true);
        assert_eq!(
            (files.set.active().name.as_str(), files.chosen.theme),
            ("Stream", ThemeMode::Light)
        );
        assert!(files.look().is_empty(), "said once");
        assert!(files.undo());
        assert_eq!((&files.set, files.chosen.theme), (&before, ThemeMode::Dark));
        assert!(!files.folder.0.join("layouts/stream.json").exists());
        assert!(
            files.look().is_empty(),
            "undoing is not a change from outside"
        );
        assert!(!files.undo());
    }

    #[test]
    fn shortcuts_from_outside_can_be_undone() {
        let mut files = Files::new("shortcuts");
        files.write("settings.json", r#"{ "shortcuts": { "pause": "f5" } }"#);
        assert_eq!(
            files.look().text(),
            "Keyboard shortcuts were changed outside Oxet."
        );
        assert_eq!(files.chosen.shortcuts.entries()["pause"], "f5");
        // A theme chosen since then has nothing to do with it.
        files.chosen.theme = ThemeMode::Light;
        files.save();
        assert!(files.undo());
        assert_eq!(files.chosen.shortcuts, Shortcuts::default());
        assert_eq!(files.chosen.theme, ThemeMode::Light);
        assert!(files.look().is_empty());

        files.write("settings.json", r#"{ "shortcuts": { "pause": "f5" } }"#);
        files.look();
        files.chosen.shortcuts.clear(tm_core::KeyAction::Search);
        assert!(!files.undo(), "the person changed them since");
    }

    #[test]
    fn colors_from_outside_can_be_undone() {
        let mut files = Files::new("colors");
        files.write(
            "settings.json",
            r##"{ "colors": { "light": { "accent": "#e05a2b" } } }"##,
        );
        let report = files.look();
        assert_eq!(report.text(), "Colors were changed outside Oxet.");
        assert!(report.changes());
        assert!(files.chosen.colors.any_changed(true));
        assert!(files.undo());
        assert_eq!(files.chosen.colors, Colors::default());
        assert!(files.look().is_empty());
    }

    #[test]
    fn undo_never_discards_your_own_later_changes() {
        let mut files = Files::new("later");
        files.write(
            "layouts/full.json",
            r#"{ "content": { "columns": ["name", "gpu"] } }"#,
        );
        files.look();
        files.set.hide(Area::Columns, "gpu").unwrap();
        files.save();
        assert!(!files.undo());
        files.write("settings.json", r#"{ "theme": "light" }"#);
        files.look();
        files.chosen.theme = ThemeMode::System;
        assert!(!files.undo());
    }

    #[test]
    fn a_mistake_is_told_to_the_person_and_to_the_tool() {
        let mut files = Files::new("told");
        files.write(
            "layouts/full.json",
            "{\n \"content\": { \"columns\": [\"gpus\"] } }",
        );
        files.write("settings.json", "{");
        let report = files.look();
        assert_eq!(
            report.text(),
            "full.json was not used. Line 2: \"columns\" has no part called \"gpus\". Did you mean \"gpu\"? One more file has a mistake."
        );
        assert!(!report.changes());
        let json = report.json("now");
        assert_eq!(json["ok"], false);
        assert_eq!(json["mistakes"][0]["file"], "full.json");
        assert_eq!(json["mistakes"][0]["line"], 2);
        assert!(files.look().is_empty());
    }

    #[test]
    fn special_cases_are_explained() {
        let mut files = Files::new("special");
        files.write(
            "commands.json",
            r#"{ "commands": [{ "name": "List", "program": "cmd" }] }"#,
        );
        std::fs::remove_file(files.folder.0.join("layouts/simple.json")).unwrap();
        files.write("layouts/full.json", "{}");
        files.set.hide(Area::Columns, "gpu").unwrap();
        let report = files.look();
        assert_eq!(
            report.text(),
            "Full changed in Oxet and outside at the same time. What you did stays. The file of Simple is back. Layouts are only deleted in Oxet. A command is waiting for your OK: List"
        );
        assert!(!report.changes());
        assert_eq!(report.json("now")["ok"], false, "the tool has to know");
        assert!(files.folder.0.join("layouts/simple.json").exists());
        assert!(files.look().is_empty());
    }

    #[test]
    fn a_waiting_command_is_not_lost_behind_later_changes() {
        let mut files = Files::new("still-waiting");
        let add = |files: &Files, names: &[&str]| {
            let commands: Vec<Value> = names
                .iter()
                .map(|name| json!({ "name": name, "program": "cmd" }))
                .collect();
            files.write(
                "commands.json",
                &json!({ "commands": commands }).to_string(),
            );
        };
        add(&files, &["List"]);
        let first = files.look().offers();
        assert!(!first.undo && first.review.is_some());
        assert!(files.look().is_empty(), "said once");

        files.write("settings.json", r#"{ "theme": "light" }"#);
        let report = files.look();
        assert_eq!(
            report.text(),
            "The theme was changed outside Oxet. A command is waiting for your OK: List"
        );
        assert_eq!(report.json("now")["waiting_for_ok"], json!(["List"]));
        assert_eq!(
            report.offers(),
            OutsideNotice {
                undo: true,
                review: first.review.clone(),
                import: false,
            }
        );
        assert!(files.look().is_empty(), "said once");

        // The newest comes first. The person may have looked at the others.
        add(&files, &["Second"]);
        let report = files.look();
        assert_eq!(report.text(), "2 commands are waiting for your OK.");
        assert_eq!(
            report.json("now")["waiting_for_ok"],
            json!(["Second", "List"])
        );
        files.write("settings.json", r#"{ "theme": "system" }"#);
        assert_eq!(
            files.look().json("now")["waiting_for_ok"],
            json!(["Second", "List"]),
            "a later change does not turn them around"
        );

        for mut command in files.commands.all().to_vec() {
            command.approval = Approval::Approved;
            files.commands.put(command);
        }
        files.write("settings.json", r#"{ "theme": "dark" }"#);
        let report = files.look();
        assert_eq!(report.text(), "The theme was changed outside Oxet.");
        assert_eq!(report.offers().review, None);
    }

    #[test]
    fn a_waiting_command_is_told_even_when_the_copy_fails() {
        let report = Report {
            theme: true,
            waiting: vec![("id".to_string(), "List".to_string())],
            ..Report::default()
        };
        let report = report.without_copy();
        assert!(!report.changes());
        assert_eq!(report.offers().review.as_deref(), Some("id"));
    }

    #[test]
    fn undo_steps_do_not_pile_up() {
        let (mut changes, _received) = OutsideChanges::new();
        let layouts = LayoutSet::built_ins();
        let chosen = Chosen {
            theme: ThemeMode::Dark,
            colors: Colors::default(),
            shortcuts: Shortcuts::default(),
        };
        for _ in 0..MAX_STEPS * 2 {
            let now = (&layouts, &chosen);
            changes.record(Step::new(now, now));
        }
        assert_eq!(changes.steps.len(), MAX_STEPS);
    }

    #[test]
    fn a_copy_is_from_before_a_whole_round_of_changes() {
        let backup = |last: u64| Backup { at: 1000, last };
        assert!(starts_round(None, 5000));
        assert!(!starts_round(Some(&backup(5000)), 5001));
        assert!(!starts_round(Some(&backup(5000)), 5000 + ROUND_SECONDS));
        assert!(starts_round(Some(&backup(5000)), 5001 + ROUND_SECONDS));
        // The clock was set back.
        assert!(starts_round(Some(&backup(5000)), 4000));
    }

    #[test]
    fn the_copy_shows_what_is_different_now() {
        let folder = Folder::new("copy");
        let copy = folder.0.join("before-change");
        let mut set = LayoutSet::built_ins();
        assert!(changed_since(&copy, &set).is_empty());
        save_backup(&copy, &set).unwrap();
        assert!(changed_since(&copy, &set).is_empty());
        set.hide(Area::Columns, "gpu").unwrap();
        set.switch("gaming");
        set.delete_active().unwrap();
        let names: Vec<String> = changed_since(&copy, &set)
            .into_iter()
            .map(|layout| layout.name)
            .collect();
        assert_eq!(names, ["Full", "Gaming"]);
        // A newer copy forgets layouts that are gone.
        save_backup(&copy, &set).unwrap();
        assert!(changed_since(&copy, &set).is_empty());
    }

    #[test]
    fn devices_are_listed_without_their_names() {
        let disk = DeviceRef {
            id: "disk:Secret Model".to_string(),
            kind: tm_core::DeviceKind::Disk,
            extra: false,
        };
        let file = this_pc(&[disk]);
        assert_eq!(
            file["devices"],
            json!([{ "name": "Disk 0", "kind": "disk", "left_out_at_first": false }])
        );
        assert!(!file.to_string().contains("Secret"));
    }
}
