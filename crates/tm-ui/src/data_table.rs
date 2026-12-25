//! Column headers and widths for the Details and Services tables.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, ScrollHandle, StatefulInteractiveElement, Styled, div, px,
};
use tm_core::{Area, LayoutContent, PartSpec};

use crate::customize::{Flow, editable, with_part_menu};
use crate::layout_switcher::{page_title, title_switcher};
use crate::process_parts::editable_toolbar;
use crate::process_table::{MAX_WIDTH, column_style};
use crate::search_box::{SearchField, page_toolbar_ids, search_box};
use crate::theme::rgb;
use crate::{HEADER_BG, MUTED, SpikeApp, TABLE_BG, TEXT, flat_action_button};

pub(crate) const HEADER_HEIGHT: f32 = 42.0;

/// Visible columns of a page with their widths.
pub(crate) fn page_columns(content: &LayoutContent, area: Area) -> Vec<(&'static PartSpec, f32)> {
    content
        .visible(area)
        .into_iter()
        .map(|column| {
            let style = column_style(area, column.id);
            let width = content
                .width(area, column.id)
                .filter(|width| width.is_finite())
                .unwrap_or(style.default);
            (column, width.clamp(style.min, MAX_WIDTH))
        })
        .collect()
}

/// Handle at the right edge of a header cell that changes the column's width.
pub(crate) fn resize_handle(
    area: Area,
    id: &'static str,
    width: f32,
    height: f32,
    cx: &mut Context<SpikeApp>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(("col-resize", part_key(area, id)))
        .absolute()
        .right(px(-5.0))
        .top_0()
        .h(px(height))
        .w(px(10.0))
        .cursor_col_resize()
        .hover(|s| s.bg(rgb(0x4a4a4a)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.start_resize(area, id, width, event, cx);
            }),
        )
}

/// Stable number for element IDs, independent of a part's position.
pub(crate) fn part_key(area: Area, id: &str) -> usize {
    tm_core::catalog()
        .iter()
        .position(|part| part.area == area && part.id == id)
        .unwrap_or(usize::MAX)
}

/// Header row. `sort` is the sorted column and whether it is descending;
/// `None` for tables that cannot be sorted.
pub(crate) fn page_header(
    app: &SpikeApp,
    area: Area,
    columns: &[(&'static PartSpec, f32)],
    table_width: f32,
    sort: Option<(&str, bool)>,
    on_sort: impl Fn(&mut SpikeApp, &'static str, &mut Context<SpikeApp>) + Copy + 'static,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let mut header = div()
        .flex()
        .flex_row()
        .items_stretch()
        .h(px(HEADER_HEIGHT))
        .w(px(table_width))
        .flex_shrink_0()
        .bg(rgb(HEADER_BG))
        .border_b_1()
        .border_color(rgb(0x343434))
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
            this.apply_resize_drag(event, cx);
        }));
    for &(column, width) in columns {
        let id = column.id;
        let cell = if app.customizing() {
            editable(app, column, Flow::Row, column.label.into_any_element(), cx)
                .h_full()
                .w(px(width))
                .flex_shrink_0()
                .text_xs()
        } else {
            let sorted = sort.filter(|(sorted, _)| *sorted == id);
            let arrow = match sorted {
                None => "",
                Some((_, true)) => " ↓",
                Some((_, false)) => " ↑",
            };
            let mut cell = div()
                .id(("header-cell", part_key(area, id)))
                .relative()
                .flex()
                .items_center()
                .h_full()
                .w(px(width))
                .flex_shrink_0()
                .px_2()
                .text_xs()
                .text_color(rgb(if sorted.is_some() { TEXT } else { MUTED }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.open_part_menu(area, id, event, cx);
                    }),
                )
                .child(format!("{}{arrow}", column.label));
            if sort.is_some() {
                cell = cell
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x2d2d2d)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| on_sort(this, id, cx)),
                    );
            }
            if column_style(area, id).align_right {
                cell = cell.justify_end();
            }
            cell
        };
        header = header.child(cell.child(resize_handle(area, id, width, HEADER_HEIGHT, cx)));
    }
    header.into_any_element()
}

/// Toolbar of Details or Services: title, search, and the layout's parts.
/// `draw` makes every part except the search box and Resume.
pub(crate) fn page_toolbar(
    app: &SpikeApp,
    title: &str,
    field: SearchField,
    compact: bool,
    draw: impl Fn(&SpikeApp, &'static str, &mut Context<SpikeApp>) -> AnyElement,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let area = field.area().unwrap_or(Area::Toolbar);
    let title = page_title(title, title_switcher(app, cx));
    if app.customizing() {
        return editable_toolbar(app, area, title, cx);
    }
    let content = &app.layouts.active().content;
    let ids = page_toolbar_ids(content, area, app.searching(field), app.paused);
    let has_search = ids.contains(&"search");
    let mut parts = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .justify_end()
        .items_center()
        .gap_2()
        .min_w(px(0.0));
    for id in ids.into_iter().filter(|id| *id != "search") {
        parts = parts.child(if id == "pause" {
            resume_button(cx)
        } else {
            let part = draw(app, id, cx);
            with_part_menu(area, id, div().child(part), cx).into_any_element()
        });
    }
    let search = has_search.then(|| {
        let search = search_box(app, field, cx);
        let search = if compact {
            search.w_full()
        } else {
            search.w(px(420.0))
        };
        with_part_menu(area, "search", div().child(search), cx)
    });
    let toolbar = div().flex().flex_shrink_0().bg(rgb(0x202020));
    if compact {
        let top = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .child(title.flex_shrink_0())
            .child(parts.flex_1());
        toolbar
            .flex_col()
            .gap_3()
            .px_4()
            .py_3()
            .child(top)
            .children(search)
            .into_any_element()
    } else {
        toolbar
            .flex_row()
            .items_center()
            .gap_4()
            .h(px(64.0))
            .px_5()
            .child(title)
            .child(div().flex().flex_1().justify_center().children(search))
            .child(parts)
            .into_any_element()
    }
}

/// Shown on every page while the numbers are frozen.
fn resume_button(cx: &mut Context<SpikeApp>) -> AnyElement {
    flat_action_button(
        "page-resume",
        "Resume",
        true,
        cx.listener(|this, _, _, cx| {
            this.paused = false;
            cx.notify();
        }),
    )
}

/// Rounded frame around a header and its rows, scrolling sideways.
pub(crate) fn table_card(
    id: &'static str,
    table_width: f32,
    h_scroll: &ScrollHandle,
    header: AnyElement,
    body: AnyElement,
) -> AnyElement {
    let table = div()
        .flex()
        .flex_col()
        .w(px(table_width))
        .flex_shrink_0()
        .flex_1()
        .min_h(px(0.0))
        .child(header)
        .child(div().flex().flex_col().flex_1().min_h(px(0.0)).child(body));
    let card = div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .min_w(px(0.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(0x333333))
        .bg(rgb(TABLE_BG))
        .child(
            div()
                .id(id)
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .min_w(px(0.0))
                .track_scroll(h_scroll)
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .child(table),
        );
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .p_2()
        .child(card)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::{BuiltIn, catalog};

    #[test]
    fn widths_follow_the_layout_and_stay_usable() {
        let mut content = LayoutContent::built_in(BuiltIn::Full);
        let widths = |content: &LayoutContent| -> Vec<(&'static str, f32)> {
            page_columns(content, Area::ServicesColumns)
                .iter()
                .map(|(part, width)| (part.id, *width))
                .collect()
        };
        assert_eq!(widths(&content)[0], ("name", 220.0));
        for (id, width) in [("name", 1.0), ("pid", f32::NAN), ("group", 333.0)] {
            content
                .widths
                .entry(Area::ServicesColumns)
                .or_default()
                .insert(id.to_string(), width);
        }
        let changed = widths(&content);
        let min = column_style(Area::ServicesColumns, "name").min;
        assert_eq!(changed[0], ("name", min));
        assert_eq!(changed[1], ("pid", 72.0));
        assert_eq!(changed[4], ("group", 333.0));
        // Processes has a Name column too, with its own width.
        assert_eq!(content.width(Area::Columns, "name"), None);
    }

    #[test]
    fn every_page_column_has_a_usable_width() {
        for part in catalog()
            .iter()
            .filter(|part| matches!(part.area, Area::DetailsColumns | Area::ServicesColumns))
        {
            let style = column_style(part.area, part.id);
            assert!(
                style.min >= 40.0 && style.default >= style.min,
                "{}",
                part.id
            );
        }
    }
}
