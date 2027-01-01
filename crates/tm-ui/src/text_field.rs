//! One line of text that can be typed into, selected, navigated by character
//! or word, and pasted into.

use std::ops::Range;

use gpui::{
    AnyElement, Bounds, ContentMask, Hsla, IntoElement, SharedString, Styled, TextAlign, TextRun,
    canvas, fill, point, px, size,
};

use crate::theme::rgb;
use crate::{DIM, TEXT};

/// Anchor and caret are byte positions on UTF-8 character boundaries.
/// When `anchor != caret`, the bytes between them are selected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TextField {
    text: String,
    anchor: usize,
    caret: usize,
}

/// What a key press did to a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldKey {
    /// The text changed.
    Changed,
    /// Only the caret or the selection moved.
    Moved,
    /// Not a key for a text field.
    Ignored,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharKind {
    Space,
    Word,
    Other,
}

fn char_kind(c: char) -> CharKind {
    if c.is_whitespace() {
        CharKind::Space
    } else if c.is_alphanumeric() || c == '_' {
        CharKind::Word
    } else {
        CharKind::Other
    }
}

impl TextField {
    pub(crate) fn new(text: &str) -> Self {
        let len = text.len();
        Self {
            text: text.to_string(),
            anchor: len,
            caret: len,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.text.clear();
        self.anchor = 0;
        self.caret = 0;
    }

    pub(crate) fn selection(&self) -> Option<Range<usize>> {
        (self.anchor != self.caret)
            .then(|| self.anchor.min(self.caret)..self.anchor.max(self.caret))
    }

    pub(crate) fn is_selected(&self) -> bool {
        self.anchor != self.caret
    }

    pub(crate) fn selected_text(&self) -> Option<&str> {
        self.selection().map(|range| &self.text[range])
    }

    pub(crate) fn cut_selected(&mut self) -> Option<String> {
        let cut = self.selected_text()?.to_string();
        self.replace_selection();
        Some(cut)
    }

    pub(crate) fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    /// The field lost the keyboard.
    pub(crate) fn leave(&mut self) {
        self.anchor = self.caret;
    }

    /// Type or paste. Line breaks become spaces.
    pub(crate) fn insert(&mut self, typed: &str) {
        self.replace_selection();
        let typed: String = typed
            .trim_end_matches(['\r', '\n'])
            .replace("\r\n", " ")
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        self.text.insert_str(self.caret, &typed);
        self.caret += typed.len();
        self.anchor = self.caret;
    }

    fn replace_selection(&mut self) -> bool {
        let Some(range) = self.selection() else {
            return false;
        };
        self.text.replace_range(range.clone(), "");
        self.caret = range.start;
        self.anchor = range.start;
        true
    }

    fn before(&self) -> Option<usize> {
        let (index, _) = self.text[..self.caret].char_indices().next_back()?;
        Some(index)
    }

    fn after(&self) -> Option<usize> {
        let next = self.text[self.caret..].chars().next()?;
        Some(self.caret + next.len_utf8())
    }

    fn word_before(&self) -> usize {
        let mut iter = self.text[..self.caret].char_indices().rev().peekable();
        while iter
            .peek()
            .is_some_and(|&(_, c)| char_kind(c) == CharKind::Space)
        {
            iter.next();
        }
        let Some((mut start, first)) = iter.next() else {
            return 0;
        };
        let kind = char_kind(first);
        while let Some(&(index, c)) = iter.peek() {
            if char_kind(c) != kind {
                break;
            }
            start = index;
            iter.next();
        }
        start
    }

    fn word_after(&self) -> usize {
        let rest = &self.text[self.caret..];
        let mut iter = rest.char_indices().peekable();
        let Some(&(_, first)) = iter.peek() else {
            return self.text.len();
        };
        let kind = char_kind(first);
        while iter.peek().is_some_and(|&(_, c)| char_kind(c) == kind) {
            iter.next();
        }
        if kind != CharKind::Space {
            while iter
                .peek()
                .is_some_and(|&(_, c)| char_kind(c) == CharKind::Space)
            {
                iter.next();
            }
        }
        iter.peek()
            .map_or(self.text.len(), |&(offset, _)| self.caret + offset)
    }

    /// Handle a key other than typing and pasting.
    pub(crate) fn key(&mut self, key: &str, control: bool, shift: bool) -> FieldKey {
        let before = self.text.len();
        match key {
            "backspace" => {
                if !self.replace_selection() {
                    let start = if control {
                        self.word_before()
                    } else {
                        self.before().unwrap_or(self.caret)
                    };
                    if start < self.caret {
                        self.text.replace_range(start..self.caret, "");
                        self.caret = start;
                        self.anchor = start;
                    }
                }
            }
            "delete" => {
                if !self.replace_selection() {
                    let end = if control {
                        self.word_after()
                    } else {
                        self.after().unwrap_or(self.caret)
                    };
                    if end > self.caret {
                        self.text.replace_range(self.caret..end, "");
                    }
                }
            }
            "left" => {
                if !shift
                    && !control
                    && let Some(range) = self.selection()
                {
                    self.caret = range.start;
                } else {
                    self.caret = if control {
                        self.word_before()
                    } else {
                        self.before().unwrap_or(0)
                    };
                }
                if !shift {
                    self.anchor = self.caret;
                }
            }
            "right" => {
                if !shift
                    && !control
                    && let Some(range) = self.selection()
                {
                    self.caret = range.end;
                } else {
                    self.caret = if control {
                        self.word_after()
                    } else {
                        self.after().unwrap_or(self.text.len())
                    };
                }
                if !shift {
                    self.anchor = self.caret;
                }
            }
            "home" => {
                self.caret = 0;
                if !shift {
                    self.anchor = 0;
                }
            }
            "end" => {
                self.caret = self.text.len();
                if !shift {
                    self.anchor = self.caret;
                }
            }
            "a" if control && !shift => {
                self.select_all();
                return FieldKey::Moved;
            }
            _ => return FieldKey::Ignored,
        }
        if self.text.len() == before {
            FieldKey::Moved
        } else {
            FieldKey::Changed
        }
    }

    /// Horizontal scroll offset in pixels so the caret stays inside `width`.
    fn scroll_offset(caret_x: f32, width: f32, caret_w: f32) -> f32 {
        let max_x = (width - caret_w - 1.0).max(0.0);
        if caret_x > max_x {
            caret_x - max_x
        } else {
            0.0
        }
    }
}

fn snap_px(value: f32, scale: f32) -> f32 {
    (value * scale).round() / scale
}

/// Whole physical pixel width (1px at 100%/125%, 2px at 150%–200%) so the
/// caret never looks wider on some characters than others.
fn caret_width(scale: f32) -> f32 {
    scale.round().max(1.0) / scale
}

/// Draws one line of text with partial selection highlighting and a
/// pixel-snapped caret bar so moving the cursor never shifts characters or
/// changes width.
pub(crate) fn field_view(field: &TextField, focused: bool, hint: &str) -> AnyElement {
    let empty = field.is_empty();
    let selection = focused.then(|| field.selection()).flatten();
    let caret = field.caret;
    let shown: SharedString = if empty {
        hint.to_string().into()
    } else {
        field.text.clone().into()
    };
    let text_color: Hsla = rgb(if empty { DIM } else { TEXT }).into();
    let caret_color: Hsla = rgb(TEXT).into();
    let sel_color: Hsla = rgb(0x2c4f72).into();
    canvas(
        move |_, _, _| {},
        move |bounds, _, window, cx| {
            let scale = window.scale_factor().max(1.0);
            let style = window.text_style();
            let font_size = style.font_size.to_pixels(window.rem_size());
            let line_height = window.line_height();
            let line = if shown.is_empty() {
                None
            } else {
                let run = TextRun {
                    len: shown.len(),
                    font: style.font(),
                    color: text_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                Some(
                    window
                        .text_system()
                        .shape_line(shown.clone(), font_size, &[run], None),
                )
            };
            let caret_w = caret_width(scale);
            let caret_offset = match (&line, empty) {
                (Some(line), false) => line.x_for_index(caret),
                _ => px(0.0),
            };
            let scroll = if focused && !empty {
                px(TextField::scroll_offset(
                    caret_offset.as_f32(),
                    bounds.size.width.as_f32(),
                    caret_w,
                ))
            } else {
                px(0.0)
            };
            let text_y = bounds.origin.y + ((bounds.size.height - line_height) * 0.5).max(px(0.0));
            let text_origin = point(bounds.origin.x + px(1.0) - scroll, text_y);

            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                if let Some(line) = &line {
                    if let Some(range) = &selection {
                        let start_x = text_origin.x + line.x_for_index(range.start);
                        let end_x = text_origin.x + line.x_for_index(range.end);
                        let sel_bounds = Bounds::new(
                            point(start_x, text_y),
                            size((end_x - start_x).max(px(0.0)), line_height),
                        );
                        window.paint_quad(fill(sel_bounds, sel_color).corner_radii(px(2.0)));
                    }
                    let _ = line.paint(text_origin, line_height, TextAlign::Left, None, window, cx);
                }
                if focused {
                    let caret_h = snap_px(
                        (font_size.as_f32() * 1.25).min(bounds.size.height.as_f32()),
                        scale,
                    );
                    let caret_y = snap_px(
                        bounds.origin.y.as_f32()
                            + ((bounds.size.height.as_f32() - caret_h) * 0.5).max(0.0),
                        scale,
                    );
                    let max_right =
                        (bounds.right().as_f32() - caret_w).max(bounds.origin.x.as_f32());
                    let raw_x = (text_origin.x + caret_offset)
                        .as_f32()
                        .clamp(bounds.origin.x.as_f32(), max_right);
                    let caret_x = snap_px(raw_x, scale);
                    let caret_bounds = Bounds::new(
                        point(px(caret_x), px(caret_y)),
                        size(px(caret_w), px(caret_h)),
                    );
                    window.paint_quad(fill(caret_bounds, caret_color));
                }
            });
        },
    )
    .flex_1()
    .min_w(px(0.0))
    .h_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_types_pastes_and_deletes() {
        let mut field = TextField::new("");
        field.insert("caf");
        field.insert("é");
        assert_eq!(field.text(), "café");
        assert_eq!(field.key("left", false, false), FieldKey::Moved);
        assert_eq!(field.key("backspace", false, false), FieldKey::Changed);
        assert_eq!(field.text(), "caé");
        field.insert("two\r\nlines\n");
        assert_eq!(field.text(), "catwo linesé");
        assert_eq!(field.key("delete", false, false), FieldKey::Changed);
        assert_eq!(field.key("delete", false, false), FieldKey::Moved);
        assert_eq!(field.text(), "catwo lines");
        field.key("home", false, false);
        assert_eq!(field.key("backspace", false, false), FieldKey::Moved);
        field.insert("X");
        assert_eq!(field.text(), "Xcatwo lines");
        assert_eq!(field.key("up", false, false), FieldKey::Ignored);
        assert_eq!(field.key("a", false, false), FieldKey::Ignored);
    }

    #[test]
    fn a_selection_is_replaced_by_the_next_key() {
        let mut field = TextField::new("old");
        assert_eq!(field.key("a", true, false), FieldKey::Moved);
        assert!(field.is_selected());
        assert_eq!(field.selected_text(), Some("old"));
        field.insert("new");
        assert_eq!(field.text(), "new");
        field.select_all();
        assert_eq!(field.key("backspace", false, false), FieldKey::Changed);
        assert_eq!(field.text(), "");
        // Left/Right without Shift collapse a selection to its edge.
        let mut field = TextField::new("keep");
        field.select_all();
        field.key("left", false, false);
        assert!(!field.is_selected());
        field.insert("-");
        assert_eq!(field.text(), "-keep");
        field.select_all();
        field.key("right", false, false);
        field.insert("!");
        assert_eq!(field.text(), "-keep!");
    }

    #[test]
    fn shift_and_ctrl_navigate_and_select_by_char_and_word() {
        let mut field = TextField::new("oxet task manager");
        // Ctrl+Left jumps by word.
        field.key("left", true, false);
        field.insert("|");
        assert_eq!(field.text(), "oxet task |manager");
        field.key("backspace", false, false);

        // Ctrl+Shift+Left selects the previous word ("task ").
        field.key("left", true, true);
        assert_eq!(field.selected_text(), Some("task "));
        // Another Shift+Left extends by 1 char over the preceding space.
        field.key("left", false, true);
        assert_eq!(field.selected_text(), Some(" task "));
        // Typing replaces ONLY the selected slice.
        field.insert(" X ");
        assert_eq!(field.text(), "oxet X manager");

        // Home + Ctrl+Right jumps past word and space.
        field.key("home", false, false);
        field.key("right", true, false);
        assert_eq!(field.caret, 5);
        // Ctrl+Right again jumps past "X ".
        field.key("right", true, false);
        assert_eq!(field.caret, 7);
        // Ctrl+Shift+Right selects "manager".
        field.key("right", true, true);
        assert_eq!(field.selected_text(), Some("manager"));
        assert_eq!(field.cut_selected().as_deref(), Some("manager"));
        assert_eq!(field.text(), "oxet X ");

        // Shift+Home selects back to the start.
        field.key("home", false, true);
        assert_eq!(field.selected_text(), Some("oxet X "));
        // Ctrl+Backspace deletes by word ("X ").
        field.key("end", false, false);
        field.key("backspace", true, false);
        assert_eq!(field.text(), "oxet ");

        // Ctrl+Delete deletes the next word + trailing space.
        let mut field = TextField::new("alpha beta gamma");
        field.key("home", false, false);
        field.key("delete", true, false);
        assert_eq!(field.text(), "beta gamma");
        // Shift+End selects from caret to end.
        field.key("right", false, false);
        field.key("end", false, true);
        assert_eq!(field.selected_text(), Some("eta gamma"));
    }

    #[test]
    fn the_caret_stays_in_view() {
        assert_eq!(TextField::scroll_offset(40.0, 200.0, 1.0), 0.0);
        assert_eq!(TextField::scroll_offset(250.0, 200.0, 1.0), 52.0);
        assert_eq!(TextField::scroll_offset(0.0, 200.0, 1.0), 0.0);
        for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            let w = caret_width(scale);
            let phys_w = w * scale;
            assert!((phys_w - phys_w.round()).abs() < 1e-4, "{scale}");
            let x = snap_px(43.27, scale);
            let phys_x = x * scale;
            assert!((phys_x - phys_x.round()).abs() < 1e-4, "{scale}");
        }
    }

    #[test]
    fn clearing_resets_text_caret_and_selection() {
        let mut field = TextField::new("steam");
        field.select_all();
        assert!(!field.is_empty());
        assert!(field.is_selected());
        field.clear();
        assert!(field.is_empty());
        assert!(!field.is_selected());
        assert_eq!(field.caret, 0);
        assert_eq!(field.anchor, 0);
        field.insert("a");
        assert_eq!(field.text(), "a");
    }
}
