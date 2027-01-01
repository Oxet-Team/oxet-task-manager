//! The search box shared by Processes, Details and Services.

use gpui::{
    ClipboardItem, Context, InteractiveElement, KeyDownEvent, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use tm_core::{Area, LayoutContent, Page};

use crate::text_field::{FieldKey, TextField, field_view};
use crate::theme::{MENU_LIT, rgb};
use crate::{MUTED, SpikeApp, TEXT, View};

/// Which page a search belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchField {
    Processes,
    Details,
    Services,
    StartupApps,
    Users,
    /// The list of hidden parts in Settings, which is not a page of its own.
    HiddenParts,
}

impl SearchField {
    /// Toolbar that holds the search box, if a layout can hide it.
    pub(crate) fn area(self) -> Option<Area> {
        match self {
            Self::Processes => Some(Area::Toolbar),
            Self::Details => Some(Area::DetailsToolbar),
            Self::Services => Some(Area::ServicesToolbar),
            Self::StartupApps => Some(Area::StartupToolbar),
            Self::Users => Some(Area::UsersToolbar),
            Self::HiddenParts => None,
        }
    }

    pub(crate) fn of(page: Page) -> Option<Self> {
        match page {
            Page::Processes => Some(Self::Processes),
            Page::Details => Some(Self::Details),
            Page::Services => Some(Self::Services),
            Page::StartupApps => Some(Self::StartupApps),
            Page::Users => Some(Self::Users),
            Page::Performance => None,
        }
    }

    fn ids(self) -> (&'static str, &'static str) {
        match self {
            Self::Processes => ("tm-search", "tm-search-clear"),
            Self::Details => ("details-search", "details-search-clear"),
            Self::Services => ("services-search", "services-search-clear"),
            Self::StartupApps => ("startup-search", "startup-search-clear"),
            Self::Users => ("users-search", "users-search-clear"),
            Self::HiddenParts => ("hidden-search", "hidden-search-clear"),
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Processes => "Type a name, publisher, or PID to search",
            Self::Details => "Type a name, PID, user, path, or command line to search",
            Self::Services => "Type a name, PID, description, status, or group to search",
            Self::StartupApps => "Type a name, publisher, status, location, or command to search",
            Self::Users => "Type a user, session ID, or process name to search",
            Self::HiddenParts => "Type to find a hidden part",
        }
    }
}

/// A search box the layout hides goes away again once it is empty.
pub(crate) fn search_keeps_focus(content: &LayoutContent, field: SearchField, query: &str) -> bool {
    let shown = field
        .area()
        .is_none_or(|area| content.shows(area, "search"));
    !query.is_empty() || shown
}

/// What a key press asks a focused search box to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchAction {
    /// Not for the search box; let shortcuts or the page handle it.
    Ignored,
    /// Only the caret or selection changed.
    Moved,
    /// The query text changed.
    Changed { deleted: bool },
    /// Copy the selected query text to the clipboard.
    Copy,
    /// Copy the selected query text and clear the field.
    Cut,
    /// Paste text from the clipboard into the field.
    Paste,
}

/// Apply one key press to a focused search field.
pub(crate) fn search_key(
    field: &mut TextField,
    key: &str,
    control: bool,
    alt: bool,
    shift: bool,
    typed: Option<&str>,
) -> SearchAction {
    // AltGr reports Control and Alt together and types a character.
    let ctrl = control && !alt;
    if ctrl && !shift {
        match key {
            "a" => {
                field.key("a", true, false);
                return SearchAction::Moved;
            }
            "v" => return SearchAction::Paste,
            "c" if field.is_selected() => return SearchAction::Copy,
            "x" if field.is_selected() => return SearchAction::Cut,
            _ => {}
        }
    }
    if !alt {
        let edit = matches!(key, "backspace" | "left" | "right" | "home" | "end")
            || (key == "delete" && (ctrl || !shift || field.is_selected()));
        if edit {
            return match field.key(key, ctrl, shift) {
                FieldKey::Changed => SearchAction::Changed { deleted: true },
                FieldKey::Moved => SearchAction::Moved,
                FieldKey::Ignored => SearchAction::Ignored,
            };
        }
    }
    if let Some(typed) = typed
        && control == alt
    {
        field.insert(typed);
        return SearchAction::Changed { deleted: false };
    }
    SearchAction::Ignored
}

/// Toolbar parts to draw on Details and Services. An active search and Resume
/// always show, so nobody is stuck with an invisible filter or frozen numbers.
pub(crate) fn page_toolbar_ids(
    content: &LayoutContent,
    area: Area,
    searching: bool,
    paused: bool,
) -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = content.visible(area).iter().map(|part| part.id).collect();
    if searching && !ids.contains(&"search") {
        ids.insert(0, "search");
    }
    if paused && !ids.contains(&"pause") {
        ids.push("pause");
    }
    ids
}

impl SpikeApp {
    pub(crate) fn search_state(&self, field: SearchField) -> (&TextField, bool) {
        match field {
            SearchField::Processes => (&self.query, self.query_focused),
            SearchField::Details => (&self.details_query, self.details_query_focused),
            SearchField::Services => (&self.services_query, self.services_query_focused),
            SearchField::StartupApps => (&self.startup_query, self.startup_query_focused),
            SearchField::Users => (&self.users_query, self.users_query_focused),
            SearchField::HiddenParts => (&self.hidden_query, self.hidden_query_focused),
        }
    }

    pub(crate) fn search_field(&self, field: SearchField) -> &TextField {
        self.search_state(field).0
    }

    pub(crate) fn search_field_mut(&mut self, field: SearchField) -> &mut TextField {
        match field {
            SearchField::Processes => &mut self.query,
            SearchField::Details => &mut self.details_query,
            SearchField::Services => &mut self.services_query,
            SearchField::StartupApps => &mut self.startup_query,
            SearchField::Users => &mut self.users_query,
            SearchField::HiddenParts => &mut self.hidden_query,
        }
    }

    pub(crate) fn focused_search(&self) -> Option<SearchField> {
        let field = match self.view {
            View::Processes => SearchField::Processes,
            View::Details => SearchField::Details,
            View::Services => SearchField::Services,
            View::StartupApps => SearchField::StartupApps,
            View::Users => SearchField::Users,
            View::Settings => SearchField::HiddenParts,
            View::Performance => return None,
        };
        self.search_state(field).1.then_some(field)
    }

    pub(crate) fn searching(&self, field: SearchField) -> bool {
        let (query, focused) = self.search_state(field);
        focused || !query.is_empty()
    }

    pub(crate) fn set_search_focus(&mut self, field: SearchField, focused: bool) {
        if !focused {
            self.search_field_mut(field).leave();
        }
        match field {
            SearchField::Processes => self.query_focused = focused,
            SearchField::Details => self.details_query_focused = focused,
            SearchField::Services => self.services_query_focused = focused,
            SearchField::StartupApps => self.startup_query_focused = focused,
            SearchField::Users => self.users_query_focused = focused,
            SearchField::HiddenParts => self.hidden_query_focused = focused,
        }
    }

    pub(crate) fn clear_search(&mut self, field: SearchField) {
        self.search_field_mut(field).clear();
        match field {
            SearchField::Processes => self.rebuild_rows(),
            SearchField::HiddenParts => {
                self.hidden_row = 0;
                self.hidden_reveal.set(true);
            }
            SearchField::Details
            | SearchField::Services
            | SearchField::StartupApps
            | SearchField::Users => {}
        }
    }

    pub(crate) fn after_search_change(&mut self, field: SearchField, deleted: bool) {
        if deleted && self.search_field(field).is_empty() {
            let keeps = search_keeps_focus(&self.layouts.active().content, field, "");
            self.set_search_focus(field, keeps);
        }
        match field {
            SearchField::Processes => self.rebuild_rows(),
            SearchField::HiddenParts => {
                self.hidden_row = 0;
                self.hidden_reveal.set(true);
            }
            SearchField::Details
            | SearchField::Services
            | SearchField::StartupApps
            | SearchField::Users => {}
        }
    }

    /// Put the text cursor in a page's search box.
    pub(crate) fn focus_search(
        &mut self,
        field: SearchField,
        select_all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_search_focus(field, true);
        if select_all {
            self.search_field_mut(field).select_all();
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Handle editing keys while a search box has focus.
    pub(crate) fn handle_search_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(field) = self.focused_search() else {
            return false;
        };
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let typed = event
            .keystroke
            .key_char
            .as_deref()
            .filter(|ch| !ch.chars().any(char::is_control));
        let action = search_key(
            self.search_field_mut(field),
            key,
            modifiers.control,
            modifiers.alt,
            modifiers.shift,
            typed,
        );
        match action {
            SearchAction::Ignored => return false,
            SearchAction::Moved => {}
            SearchAction::Changed { deleted } => self.after_search_change(field, deleted),
            SearchAction::Copy => {
                if let Some(text) = self.search_field(field).selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                }
            }
            SearchAction::Cut => {
                if let Some(text) = self.search_field_mut(field).cut_selected() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.after_search_change(field, true);
                }
            }
            SearchAction::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                    && !text.is_empty()
                {
                    self.search_field_mut(field).insert(&text);
                    self.after_search_change(field, false);
                }
            }
        }
        cx.notify();
        true
    }
}

pub(crate) fn search_box(
    app: &SpikeApp,
    field: SearchField,
    cx: &mut Context<SpikeApp>,
) -> gpui::Stateful<gpui::Div> {
    let (query, focused) = app.search_state(field);
    let empty = query.is_empty();
    let (id, clear_id) = field.ids();
    let search = div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .h(px(32.0))
        .pl(px(12.0))
        .pr(px(6.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(if focused { 0x4c7fb8 } else { 0x383838 }))
        .bg(rgb(0x282828))
        .aria_label("Search")
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| this.focus_search(field, false, window, cx)),
        )
        .child(field_view(query, focused, field.hint()));
    if empty {
        return search;
    }
    search.child(
        div()
            .id(clear_id)
            .ml(px(4.0))
            .flex()
            .items_center()
            .justify_center()
            .w(px(22.0))
            .h(px(22.0))
            .rounded_sm()
            .text_color(rgb(MUTED))
            .cursor_pointer()
            .aria_label("Clear search")
            .hover(|s| s.bg(rgb(MENU_LIT)).text_color(rgb(TEXT)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.clear_search(field);
                    let keeps = search_keeps_focus(&this.layouts.active().content, field, "");
                    this.set_search_focus(field, keeps);
                    window.focus(&this.focus, cx);
                    cx.notify();
                }),
            )
            .child("×"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::{BuiltIn, LayoutSet};

    #[test]
    fn a_hidden_search_appears_while_searching_on_every_page() {
        for (field, area) in [
            (SearchField::Details, Area::DetailsToolbar),
            (SearchField::Services, Area::ServicesToolbar),
        ] {
            let mut set = LayoutSet::built_ins();
            set.hide(area, "search").unwrap();
            let content = &set.active().content;
            assert!(!page_toolbar_ids(content, area, false, false).contains(&"search"));
            assert_eq!(page_toolbar_ids(content, area, true, false)[0], "search");
            assert!(search_keeps_focus(content, field, "x"));
            assert!(!search_keeps_focus(content, field, ""));
        }
    }

    #[test]
    fn resume_shows_on_every_page_while_paused() {
        let content = LayoutContent::built_in(BuiltIn::Full);
        for area in [Area::DetailsToolbar, Area::ServicesToolbar] {
            assert!(!page_toolbar_ids(&content, area, false, false).contains(&"pause"));
            assert_eq!(
                page_toolbar_ids(&content, area, false, true).last(),
                Some(&"pause")
            );
        }
    }

    #[test]
    fn hidden_parts_search_keeps_focus_when_cleared() {
        let content = LayoutContent::built_in(BuiltIn::Full);
        assert!(search_keeps_focus(&content, SearchField::HiddenParts, ""));
    }

    #[test]
    fn ctrl_a_arrows_home_end_and_delete_edit_the_search_field() {
        let mut field = TextField::new("steam");
        // Ctrl+A selects everything and typing replaces it.
        assert_eq!(
            search_key(&mut field, "a", true, false, false, None),
            SearchAction::Moved
        );
        assert!(field.is_selected());
        assert_eq!(
            search_key(&mut field, "c", false, false, false, Some("c")),
            SearchAction::Changed { deleted: false }
        );
        assert_eq!(field.text(), "c");
        assert_eq!(
            search_key(&mut field, "o", false, false, false, Some("o")),
            SearchAction::Changed { deleted: false }
        );
        assert_eq!(
            search_key(&mut field, "d", false, false, false, Some("d")),
            SearchAction::Changed { deleted: false }
        );
        assert_eq!(
            search_key(&mut field, "e", false, false, false, Some("e")),
            SearchAction::Changed { deleted: false }
        );
        assert_eq!(field.text(), "code");

        // Left, Home, End, Right and Delete move and edit inside the text.
        assert_eq!(
            search_key(&mut field, "left", false, false, false, None),
            SearchAction::Moved
        );
        assert_eq!(
            search_key(&mut field, "delete", false, false, false, None),
            SearchAction::Changed { deleted: true }
        );
        assert_eq!(field.text(), "cod");
        assert_eq!(
            search_key(&mut field, "home", false, false, false, None),
            SearchAction::Moved
        );
        assert_eq!(
            search_key(&mut field, "delete", false, false, false, None),
            SearchAction::Changed { deleted: true }
        );
        assert_eq!(field.text(), "od");
        assert_eq!(
            search_key(&mut field, "end", false, false, false, None),
            SearchAction::Moved
        );
        assert_eq!(
            search_key(&mut field, "s", false, false, false, Some("s")),
            SearchAction::Changed { deleted: false }
        );
        assert_eq!(field.text(), "ods");
        assert_eq!(
            search_key(&mut field, "home", false, false, false, None),
            SearchAction::Moved
        );
        assert_eq!(
            search_key(&mut field, "right", false, false, false, None),
            SearchAction::Moved
        );
        assert_eq!(
            search_key(&mut field, "x", false, false, false, Some("x")),
            SearchAction::Changed { deleted: false }
        );
        assert_eq!(field.text(), "oxds");
    }

    #[test]
    fn search_keys_handle_clipboard_altgr_and_leave_shortcuts_alone() {
        let mut field = TextField::new("oxet");
        // Without a selection, Ctrl+C and Ctrl+X fall through to shortcuts.
        assert_eq!(
            search_key(&mut field, "c", true, false, false, None),
            SearchAction::Ignored
        );
        assert_eq!(
            search_key(&mut field, "x", true, false, false, None),
            SearchAction::Ignored
        );
        // With everything selected, Ctrl+C copies and Ctrl+X cuts.
        field.select_all();
        assert_eq!(
            search_key(&mut field, "c", true, false, false, None),
            SearchAction::Copy
        );
        assert_eq!(
            search_key(&mut field, "x", true, false, false, None),
            SearchAction::Cut
        );
        assert_eq!(
            search_key(&mut field, "v", true, false, false, None),
            SearchAction::Paste
        );
        // AltGr (Control + Alt) types its character instead of acting as Ctrl.
        field.leave();
        assert_eq!(
            search_key(&mut field, "q", true, true, false, Some("@")),
            SearchAction::Changed { deleted: false }
        );
        assert_eq!(field.text(), "oxet@");
        // Shift+arrows, Ctrl+arrows, Ctrl+Shift+arrows, Ctrl+Backspace/Delete work.
        let mut words = TextField::new("oxet task manager");
        assert_eq!(
            search_key(&mut words, "left", true, false, false, None),
            SearchAction::Moved
        );
        assert_eq!(
            search_key(&mut words, "left", true, false, true, None),
            SearchAction::Moved
        );
        assert_eq!(words.selected_text(), Some("task "));
        assert_eq!(
            search_key(&mut words, "left", false, false, true, None),
            SearchAction::Moved
        );
        assert_eq!(words.selected_text(), Some(" task "));
        assert_eq!(
            search_key(&mut words, "backspace", false, false, false, None),
            SearchAction::Changed { deleted: true }
        );
        assert_eq!(words.text(), "oxetmanager");

        // Page navigation and app shortcuts are left alone.
        for (key, ctrl, alt, shift) in [
            ("up", false, false, false),
            ("down", false, false, false),
            ("escape", false, false, false),
            ("enter", false, false, false),
            ("f", true, false, false),
            ("k", true, false, false),
            ("delete", false, false, true),
        ] {
            assert_eq!(
                search_key(&mut field, key, ctrl, alt, shift, None),
                SearchAction::Ignored,
                "{key}"
            );
        }
    }
}
