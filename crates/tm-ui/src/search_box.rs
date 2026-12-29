//! The search box shared by Processes, Details and Services.

use gpui::{
    Context, InteractiveElement, MouseButton, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use tm_core::{Area, LayoutContent, Page};

use crate::theme::{MENU_LIT, rgb};
use crate::{DIM, MUTED, SpikeApp, TEXT};

/// Which page a search belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchField {
    Processes,
    Details,
    Services,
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
            Self::HiddenParts => None,
        }
    }

    pub(crate) fn of(page: Page) -> Option<Self> {
        match page {
            Page::Processes => Some(Self::Processes),
            Page::Details => Some(Self::Details),
            Page::Services => Some(Self::Services),
            Page::Performance => None,
        }
    }

    fn ids(self) -> (&'static str, &'static str) {
        match self {
            Self::Processes => ("tm-search", "tm-search-clear"),
            Self::Details => ("details-search", "details-search-clear"),
            Self::Services => ("services-search", "services-search-clear"),
            Self::HiddenParts => ("hidden-search", "hidden-search-clear"),
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Processes => "Type a name, publisher, or PID to search",
            Self::Details => "Type a name, PID, user, path, or command line to search",
            Self::Services => "Type a name, PID, description, status, or group to search",
            Self::HiddenParts => "Type to find a hidden part",
        }
    }
}

/// A search box the layout hides goes away again once it is empty.
pub(crate) fn search_keeps_focus(content: &LayoutContent, field: SearchField, query: &str) -> bool {
    let shown = field
        .area()
        .is_some_and(|area| content.shows(area, "search"));
    !query.is_empty() || shown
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
    pub(crate) fn search_state(&self, field: SearchField) -> (&str, bool) {
        match field {
            SearchField::Processes => (&self.query, self.query_focused),
            SearchField::Details => (&self.details_query, self.details_query_focused),
            SearchField::Services => (&self.services_query, self.services_query_focused),
            SearchField::HiddenParts => (&self.hidden_query, self.hidden_query_focused),
        }
    }

    pub(crate) fn searching(&self, field: SearchField) -> bool {
        let (query, focused) = self.search_state(field);
        focused || !query.is_empty()
    }

    pub(crate) fn set_search_focus(&mut self, field: SearchField, focused: bool) {
        match field {
            SearchField::Processes => self.query_focused = focused,
            SearchField::Details => self.details_query_focused = focused,
            SearchField::Services => self.services_query_focused = focused,
            SearchField::HiddenParts => self.hidden_query_focused = focused,
        }
    }

    pub(crate) fn clear_search(&mut self, field: SearchField) {
        match field {
            SearchField::Processes => {
                self.query.clear();
                self.rebuild_rows();
            }
            SearchField::Details => self.details_query.clear(),
            SearchField::Services => self.services_query.clear(),
            SearchField::HiddenParts => self.hidden_query.clear(),
        }
    }

    /// Put the text cursor in a page's search box.
    pub(crate) fn focus_search(
        &mut self,
        field: SearchField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_search_focus(field, true);
        window.focus(&self.focus, cx);
        cx.notify();
    }
}

pub(crate) fn search_box(
    app: &SpikeApp,
    field: SearchField,
    cx: &mut Context<SpikeApp>,
) -> gpui::Stateful<gpui::Div> {
    let (query, focused) = app.search_state(field);
    let empty = query.is_empty();
    let text = if empty {
        field.hint().to_string()
    } else {
        format!("{query}{}", if focused { "|" } else { "" })
    };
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
        .text_color(rgb(if empty { DIM } else { TEXT }))
        .aria_label("Search")
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| this.focus_search(field, window, cx)),
        )
        .child(div().flex_1().min_w(px(0.0)).truncate().child(text));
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
}
