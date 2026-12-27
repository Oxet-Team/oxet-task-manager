//! Column headers and widths for the Details and Services tables.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, ScrollHandle, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, div, px,
};
use tm_core::{Area, LayoutContent, PartSpec};

use crate::customize::{Flow, Zone, editable, part_spot, with_zone_menu};
use crate::layout_switcher::{page_title, title_switcher};
use crate::process_table::{MAX_WIDTH, column_style};
use crate::scroll_bar::{STRIP, ScrollBars, scroll_bars};
use crate::search_box::{SearchField, page_toolbar_ids, search_box};
use crate::theme::rgb;
use crate::toolbar::{editable_toolbar, toolbar_row};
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
                .child(format!("{}{arrow}", column.label))
                .child(part_spot(app, column));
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
    with_zone_menu(header, Zone::Area(area), cx).into_any_element()
}

/// Toolbar of Details or Services: title, search, and the layout's parts.
/// `draw` makes every part except the search box and Resume.
pub(crate) fn page_toolbar(
    app: &SpikeApp,
    title: &str,
    field: SearchField,
    draw: impl Fn(&SpikeApp, &'static str, &mut Context<SpikeApp>) -> AnyElement,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let area = field.area().unwrap_or(Area::Toolbar);
    let title = page_title(title, title_switcher(app, cx));
    if app.customizing() {
        return editable_toolbar(app, area, title, cx);
    }
    let content = &app.layouts.active().content;
    let parts = page_toolbar_ids(content, area, app.searching(field), app.paused)
        .into_iter()
        .map(|id| {
            let part = match id {
                "search" => search_box(app, field, cx).w_full().into_any_element(),
                "pause" => resume_button(cx),
                _ => draw(app, id, cx),
            };
            (id, part)
        })
        .collect();
    toolbar_row(app, area, title, parts, cx)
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

/// Width of a table with columns this wide. One that has to scroll sideways
/// ends in room for the scroll bar of its rows, which would cover numbers.
pub(crate) fn table_width(columns: f32, available: f32) -> f32 {
    if columns > available {
        columns + STRIP
    } else {
        available
    }
}

/// Scrolls a table sideways, with a scroll bar for that and one for its rows.
pub(crate) fn table_scroll(
    id: &'static str,
    h_scroll: &ScrollHandle,
    rows: Option<&UniformListScrollHandle>,
    table: gpui::Div,
) -> ScrollBars {
    let rows = rows.map(|rows| rows.0.borrow().base_handle.clone());
    let area = div()
        .id(id)
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .min_w(px(0.0))
        .track_scroll(h_scroll)
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .child(table);
    scroll_bars(id, area, rows.as_ref(), Some(h_scroll))
}

/// Rounded frame around a header and its rows, scrolling sideways.
pub(crate) fn table_card(
    id: &'static str,
    table_width: f32,
    h_scroll: &ScrollHandle,
    // The rows, unless there are none.
    rows: Option<&UniformListScrollHandle>,
    header: AnyElement,
    body: AnyElement,
    add_chip: Option<AnyElement>,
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
        .child(table_scroll(id, h_scroll, rows, table))
        .children(add_chip);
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
    fn a_table_that_scrolls_sideways_has_room_for_a_scroll_bar() {
        assert_eq!(table_width(500.0, 800.0), 800.0);
        assert_eq!(table_width(800.0, 800.0), 800.0);
        assert_eq!(table_width(900.0, 800.0), 900.0 + STRIP);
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
