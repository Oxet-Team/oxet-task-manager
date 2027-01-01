//! Settings > Colors: choosing colors, while the rest of Oxet shows them.

use gpui::{
    AnyElement, Bounds, ClipboardItem, Context, DispatchPhase, HitboxBehavior, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, StatefulInteractiveElement, Styled, Window, canvas, div, fill, hsla,
    linear_color_stop, linear_gradient, point, px, size,
};
use tm_core::{ColorPart, Colors, Hsv, color_text, parse_color};

use crate::own_commands::row_button;
use crate::search_box::SearchField;
use crate::text_field::{FieldKey, TextField, field_view};
use crate::theme::{self, WARNING, exact, in_usual_colors, rgb};
use crate::{DIM, MUTED, SpikeApp, TEXT, flat_action_button};

/// Behind the color under the mouse, and the one being changed.
const ROW_LIT: u32 = 0x31363d;
const WIDTH: f32 = 240.0;
const SQUARE_HEIGHT: f32 = 140.0;
const STRIP_HEIGHT: f32 = 16.0;
const KNOB: f32 = 12.0;

/// What Settings is waiting for in its Colors section.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ColorEdit {
    Pick(Picker),
    /// Whether to reset every color of the light or the dark theme.
    ResetAll {
        light: bool,
    },
}

impl ColorEdit {
    /// The theme it is about.
    pub(crate) fn is_light(&self) -> bool {
        match self {
            Self::Pick(picker) => picker.light,
            Self::ResetAll { light } => *light,
        }
    }
}

/// A part of the picker that the pointer can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slider {
    /// Saturation from left to right, brightness from bottom to top.
    Square,
    /// The hue, from left to right.
    Strip,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Picker {
    light: bool,
    part: ColorPart,
    /// What Cancel goes back to. `None` is the usual color.
    before: Option<u32>,
    color: u32,
    /// Apart from `color`, because gray has no hue to come back to.
    hsv: Hsv,
    typed: TextField,
    held: Option<Slider>,
}

impl Picker {
    fn new(light: bool, part: ColorPart, before: Option<u32>, color: u32) -> Self {
        let mut typed = TextField::new(&color_text(color));
        typed.select_all();
        Self {
            light,
            part,
            before,
            color,
            hsv: Hsv::from_color(color),
            typed,
            held: None,
        }
    }

    /// Move a slider. `x` and `y` are from 0 to 1, from the top left.
    fn slide(&mut self, slider: Slider, x: f32, y: f32) {
        let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        match slider {
            Slider::Square => (self.hsv.saturation, self.hsv.value) = (x, 1.0 - y),
            Slider::Strip => self.hsv.hue = x,
        }
        self.color = self.hsv.color();
        self.typed = TextField::new(&color_text(self.color));
    }

    /// Use the typed text. Short forms such as "#fa0" only count once it is
    /// `done`, because they are also the start of longer ones.
    fn use_typed(&mut self, done: bool) -> bool {
        let text = self.typed.text().trim();
        let Some(color) = parse_color(text) else {
            return false;
        };
        if !done && text.trim_start_matches('#').len() < 6 {
            return false;
        }
        if color != self.color {
            self.color = color;
            self.hsv = Hsv::from_color(color);
        }
        true
    }
}

impl SpikeApp {
    /// The colors without one that is still being chosen.
    pub(crate) fn kept_colors(&self) -> Colors {
        let mut colors = self.colors.clone();
        if let Some(ColorEdit::Pick(picker)) = &self.color_edit {
            colors.set(picker.light, picker.part, picker.before);
        }
        colors
    }

    fn pick_color(&mut self, part: ColorPart, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_color(true, cx);
        let light = theme::is_light();
        let before = self.colors.get(light, part);
        let picker = Picker::new(light, part, before, theme::part_color(part));
        self.wait_for_color(ColorEdit::Pick(picker), window, cx);
    }

    fn wait_for_color(&mut self, edit: ColorEdit, window: &mut Window, cx: &mut Context<Self>) {
        self.color_edit = Some(edit);
        self.key_edit = None;
        self.set_search_focus(SearchField::HiddenParts, false);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Change the picker and show its color everywhere.
    fn change_picker(&mut self, change: impl FnOnce(&mut Picker), cx: &mut Context<Self>) {
        let Some(ColorEdit::Pick(picker)) = &mut self.color_edit else {
            return;
        };
        let before = picker.color;
        change(picker);
        if picker.color != before {
            self.colors
                .set(picker.light, picker.part, Some(picker.color));
        }
        cx.notify();
    }

    /// Close the picker with its color, or with the one from before.
    pub(crate) fn finish_color(&mut self, keep: bool, cx: &mut Context<Self>) {
        if keep {
            self.change_picker(|picker| _ = picker.use_typed(true), cx);
        } else {
            self.colors = self.kept_colors();
        }
        let kept = self.kept_colors();
        if self.color_edit.take().is_none() {
            return;
        }
        if self.colors != kept {
            self.persist_preferences(cx);
        }
        cx.notify();
    }

    fn reset_color(&mut self, part: ColorPart, cx: &mut Context<Self>) {
        self.finish_color(true, cx);
        self.colors.set(theme::is_light(), part, None);
        self.persist_preferences(cx);
        cx.notify();
    }

    fn reset_colors(&mut self, cx: &mut Context<Self>) {
        self.color_edit = None;
        self.colors.reset(theme::is_light());
        self.persist_preferences(cx);
        self.show_notice(true, "Colors reset.", cx);
        cx.notify();
    }

    /// Key presses while a color is being chosen.
    pub(crate) fn handle_color_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let (key, modifiers) = (keystroke.key.as_str(), keystroke.modifiers);
        if matches!(key, "escape" | "enter") {
            if event.is_held {
                return;
            }
            let ready = match &self.color_edit {
                Some(ColorEdit::Pick(picker)) => parse_color(picker.typed.text()).is_some(),
                _ => false,
            };
            match (key, &self.color_edit) {
                ("escape", _) => self.finish_color(false, cx),
                (_, Some(ColorEdit::ResetAll { .. })) => self.reset_colors(cx),
                _ if ready => self.finish_color(true, cx),
                _ => {}
            }
            return;
        }
        // AltGr reports Control and Alt together and types a character.
        let control = modifiers.control && !modifiers.alt;
        if control && !modifiers.shift && key == "c" {
            if let Some(ColorEdit::Pick(picker)) = &self.color_edit {
                let text = picker
                    .typed
                    .selected_text()
                    .unwrap_or(picker.typed.text())
                    .to_string();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            return;
        }
        if control && !modifiers.shift && key == "x" {
            let mut cut = None;
            self.change_picker(
                |picker| {
                    cut = picker.typed.cut_selected();
                    picker.use_typed(false);
                },
                cx,
            );
            if let Some(text) = cut {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            return;
        }
        let pasted = (control && key == "v")
            .then(|| cx.read_from_clipboard().and_then(|item| item.text()))
            .flatten();
        let typed = keystroke
            .key_char
            .as_deref()
            .filter(|typed| !typed.chars().any(char::is_control))
            .filter(|_| modifiers.control == modifiers.alt);
        self.change_picker(
            |picker| {
                if let Some(text) = &pasted {
                    picker.typed.insert(text.trim());
                } else if picker.typed.key(key, control, modifiers.shift) == FieldKey::Ignored
                    && let Some(typed) = typed
                {
                    picker.typed.insert(typed);
                }
                picker.use_typed(false);
            },
            cx,
        );
    }
}

/// What is hard to read because of the color of a part.
fn warning(part: ColorPart, clashes: &[ColorPart], chosen: bool) -> Option<String> {
    use ColorPart as P;
    let names: Vec<&str> = clashes.iter().map(|part| part.label()).collect();
    let names = names.join(", ");
    match part {
        _ if clashes.is_empty() => None,
        P::Cpu | P::Ram | P::Disk | P::Network | P::Gpu => {
            Some("Its graphs are hard to see on their background.".to_string())
        }
        P::Text | P::QuietText | P::Status => Some(format!("Hard to read on: {names}")),
        // The texts say it too, but this is the color that was changed.
        _ => chosen.then(|| format!("Hard to read on it: {names}")),
    }
}

/// Content of Settings > Colors. It has the usual colors itself, so everyone
/// can find the way back.
pub(crate) fn color_settings(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let light = theme::is_light();
    let shown: Vec<_> = ColorPart::ALL
        .into_iter()
        .map(|part| {
            let chosen = app.colors.get(light, part).is_some();
            let warning = warning(part, &theme::clashes(part), chosen);
            (part, theme::part_color(part), chosen, warning)
        })
        .collect();
    in_usual_colors(|| {
        let mut list = div()
            .flex()
            .flex_col()
            .rounded_md()
            .bg(rgb(0x202020))
            .border_1()
            .border_color(rgb(0x343434))
            .py_1()
            .child(head(app, light, cx));
        for (part, color, chosen, warning) in shown {
            let picker = match &app.color_edit {
                Some(ColorEdit::Pick(picker)) if (picker.part, picker.light) == (part, light) => {
                    Some(picker)
                }
                _ => None,
            };
            list = list.child(color_row(
                part,
                color,
                chosen,
                warning,
                picker.is_some(),
                cx,
            ));
            list = list.children(picker.map(|picker| picker_view(picker, cx)));
        }
        vec![div().py_4().child(list).into_any_element()]
    })
}

fn head(app: &SpikeApp, light: bool, cx: &mut Context<SpikeApp>) -> AnyElement {
    let (this, other) = if light {
        ("light", "dark")
    } else {
        ("dark", "light")
    };
    let mut control = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap_2();
    if app.color_edit == Some(ColorEdit::ResetAll { light }) {
        control = control
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("Reset every color?"),
            )
            .child(flat_action_button(
                "colors-reset-cancel",
                "Cancel",
                true,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.finish_color(false, cx);
                }),
            ))
            .child(flat_action_button(
                "colors-reset-confirm",
                "Reset",
                true,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.reset_colors(cx);
                }),
            ));
    } else {
        control = control.child(flat_action_button(
            "colors-reset-all",
            "Reset all",
            app.colors.any_changed(light),
            cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.finish_color(true, cx);
                this.wait_for_color(ColorEdit::ResetAll { light }, window, cx);
            }),
        ));
    }
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_6()
        .px_3()
        .py_2()
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_xs()
                .text_color(rgb(DIM))
                .child(format!(
                    "Click a color of the {this} theme to change it. The {other} theme has its own. This list always keeps its usual colors, so you can read it."
                )),
        )
        .child(control)
        .into_any_element()
}

fn color_row(
    part: ColorPart,
    color: u32,
    chosen: bool,
    warning: Option<String>,
    open: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let index = part as usize;
    let mut row = div()
        .id(("color-row", index))
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .px_3()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .aria_label(format!("{}: {}", part.label(), color_text(color)))
        .hover(|s| s.bg(rgb(ROW_LIT)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if open {
                    this.finish_color(true, cx);
                } else {
                    this.pick_color(part, window, cx);
                }
            }),
        )
        .child(swatch(color, 24.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_color(rgb(TEXT))
                .child(part.label())
                .child(div().text_xs().text_color(rgb(DIM)).child(part.about()))
                .children(warning.map(|text| div().text_xs().text_color(rgb(WARNING)).child(text))),
        );
    if open {
        row = row.bg(rgb(ROW_LIT));
    }
    row.children((chosen && !open).then(|| {
        row_button(
            "color-reset",
            index,
            "Reset",
            move |this, cx| {
                cx.stop_propagation();
                this.reset_color(part, cx);
            },
            cx,
        )
    }))
    .child(
        div()
            .flex_shrink_0()
            .w(px(64.0))
            .text_sm()
            .text_color(rgb(if chosen { TEXT } else { DIM }))
            .child(color_text(color)),
    )
    .into_any_element()
}

pub(crate) fn swatch(color: u32, side: f32) -> AnyElement {
    div()
        .flex_shrink_0()
        .size(px(side))
        .rounded_md()
        .border_1()
        .border_color(rgb(0x6a6a6a))
        .bg(exact(color))
        .into_any_element()
}

fn picker_view(picker: &Picker, cx: &mut Context<SpikeApp>) -> AnyElement {
    let sliders = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap_2()
        .child(slider(picker, Slider::Square, cx))
        .child(slider(picker, Slider::Strip, cx));
    let wrong = parse_color(picker.typed.text()).is_none();
    let field = div()
        .id("color-code")
        .flex()
        .items_center()
        .h(px(28.0))
        .w(px(110.0))
        .px_2()
        .border_1()
        .border_color(rgb(0x4c7fb8))
        .bg(rgb(0x1c1c1c))
        .text_sm()
        .aria_label("Color code")
        .child(field_view(&picker.typed, true, ""));
    let hint = if wrong {
        div()
            .text_color(rgb(WARNING))
            .child("Use a code such as #e05a2b.")
    } else {
        div()
            .text_color(rgb(DIM))
            .child("Drag, or type a code. Esc cancels.")
    };
    let side = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(swatch(picker.color, 28.0))
                .child(field),
        )
        .child(hint.text_xs())
        .child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(flat_action_button(
                    "color-done",
                    "Done",
                    !wrong,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.finish_color(true, cx);
                    }),
                ))
                .child(flat_action_button(
                    "color-cancel",
                    "Cancel",
                    true,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.finish_color(false, cx);
                    }),
                )),
        );
    div()
        .id("color-picker")
        .flex()
        .flex_row()
        .flex_wrap()
        .flex_shrink_0()
        .gap_4()
        .px_3()
        .py_3()
        // A click beside the sliders is not an answer.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(sliders)
        .child(side)
        .into_any_element()
}

fn paint_square(bounds: Bounds<Pixels>, hue: f32, window: &mut Window) {
    let pure = Hsv {
        hue,
        saturation: 1.0,
        value: 1.0,
    };
    let (white, black) = (
        |alpha| hsla(0.0, 0.0, 1.0, alpha),
        |alpha| hsla(0.0, 0.0, 0.0, alpha),
    );
    window.paint_quad(fill(bounds, exact(pure.color())));
    let to_right = linear_gradient(
        90.0,
        linear_color_stop(white(1.0), 0.0),
        linear_color_stop(white(0.0), 1.0),
    );
    window.paint_quad(fill(bounds, to_right));
    let to_bottom = linear_gradient(
        180.0,
        linear_color_stop(black(0.0), 0.0),
        linear_color_stop(black(1.0), 1.0),
    );
    window.paint_quad(fill(bounds, to_bottom));
}

fn paint_strip(bounds: Bounds<Pixels>, window: &mut Window) {
    const STEPS: u8 = 6;
    let hue = |step: u8| {
        let hue = f32::from(step) / f32::from(STEPS);
        let color = Hsv {
            hue,
            saturation: 1.0,
            value: 1.0,
        };
        exact(color.color())
    };
    let width = bounds.size.width / f32::from(STEPS);
    for step in 0..STEPS {
        let start = point(bounds.left() + width * f32::from(step), bounds.top());
        let piece = Bounds::new(start, size(width, bounds.size.height));
        let colors = linear_gradient(
            90.0,
            linear_color_stop(hue(step), 0.0),
            linear_color_stop(hue(step + 1), 1.0),
        );
        window.paint_quad(fill(piece, colors));
    }
}

/// A ring at the chosen place, dark around white to be seen on any color.
fn paint_knob(at: gpui::Point<Pixels>, color: u32, window: &mut Window) {
    let ring = |side: f32, background: gpui::Rgba, border: f32, line: gpui::Hsla| {
        let corner = point(at.x - px(side / 2.0), at.y - px(side / 2.0));
        gpui::quad(
            Bounds::new(corner, size(px(side), px(side))),
            px(side / 2.0),
            background,
            px(border),
            line,
            Default::default(),
        )
    };
    window.paint_quad(ring(KNOB + 2.0, exact(color), 1.0, gpui::black()));
    window.paint_quad(ring(KNOB, exact(color), 2.0, gpui::white()));
}

fn slider(picker: &Picker, slider: Slider, cx: &mut Context<SpikeApp>) -> AnyElement {
    let app = cx.entity();
    let (hsv, color) = (picker.hsv, picker.color);
    let height = match slider {
        Slider::Square => SQUARE_HEIGHT,
        Slider::Strip => STRIP_HEIGHT,
    };
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            let at = |x: f32, y: f32| {
                point(
                    bounds.left() + bounds.size.width * x,
                    bounds.top() + bounds.size.height * y,
                )
            };
            match slider {
                Slider::Square => {
                    paint_square(bounds, hsv.hue, window);
                    paint_knob(at(hsv.saturation, 1.0 - hsv.value), color, window);
                }
                Slider::Strip => {
                    paint_strip(bounds, window);
                    let pure = Hsv {
                        saturation: 1.0,
                        value: 1.0,
                        ..hsv
                    };
                    paint_knob(at(hsv.hue, 0.5), pure.color(), window);
                }
            }
            let slide = move |at: gpui::Point<Pixels>, picker: &mut Picker| {
                let x = (at.x - bounds.left()) / bounds.size.width;
                let y = (at.y - bounds.top()) / bounds.size.height;
                picker.slide(slider, x, y);
            };
            window.on_mouse_event({
                let app = app.clone();
                move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && hitbox.is_hovered(window)
                    {
                        app.update(cx, |app, cx| {
                            let change = |picker: &mut Picker| {
                                picker.held = Some(slider);
                                slide(event.position, picker);
                            };
                            app.change_picker(change, cx);
                        });
                    }
                }
            });
            let holds = move |app: &SpikeApp| {
                matches!(&app.color_edit, Some(ColorEdit::Pick(picker)) if picker.held == Some(slider))
            };
            // Before anything else, so nothing under the pointer reacts to it.
            window.on_mouse_event({
                let app = app.clone();
                move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || !holds(app.read(cx)) {
                        return;
                    }
                    let pressed = event.pressed_button == Some(MouseButton::Left);
                    if pressed {
                        cx.stop_propagation();
                    }
                    app.update(cx, |app, cx| {
                        let change = |picker: &mut Picker| {
                            if pressed {
                                slide(event.position, picker);
                            } else {
                                picker.held = None;
                            }
                        };
                        app.change_picker(change, cx);
                    });
                }
            });
            window.on_mouse_event({
                let app = app.clone();
                move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && holds(app.read(cx)) {
                        app.update(cx, |app, cx| {
                            app.change_picker(|picker| picker.held = None, cx);
                        });
                    }
                }
            });
        },
    )
    .w(px(WIDTH))
    .h(px(height))
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picker(color: u32) -> Picker {
        Picker::new(false, ColorPart::Accent, None, color)
    }

    #[test]
    fn dragging_changes_the_color_and_its_code() {
        let mut picker = picker(0x00ff00);
        picker.slide(Slider::Square, 1.0, 0.0);
        assert_eq!(picker.color, 0x00ff00);
        // Outside the square counts as its edge.
        picker.slide(Slider::Square, -3.0, 0.5);
        assert_eq!((picker.color, picker.typed.text()), (0x808080, "#808080"));
        // Gray has no hue, but the one from before comes back.
        picker.slide(Slider::Square, 1.0, -1.0);
        assert_eq!(picker.color, 0x00ff00);
        picker.slide(Slider::Strip, 2.0 / 3.0, 0.0);
        assert_eq!(picker.color, 0x0000ff);
    }

    #[test]
    fn a_typed_code_counts_as_soon_as_it_is_complete() {
        let mut picker = picker(0x123456);
        assert!(picker.typed.is_selected(), "typing replaces it");
        for (typed, color) in [
            ("#fa0", 0x123456),
            ("0", 0x123456),
            ("0", 0x123456),
            ("7", 0xfa0007),
        ] {
            picker.typed.insert(typed);
            picker.use_typed(false);
            assert_eq!(picker.color, color, "{}", picker.typed.text());
        }
        picker.typed.select_all();
        picker.typed.insert("#fa0");
        assert!(picker.use_typed(true));
        assert_eq!(picker.color, 0xffaa00);
        picker.typed.insert("red");
        assert!(!picker.use_typed(true));
        assert_eq!(picker.color, 0xffaa00);
    }

    #[test]
    fn warnings_say_what_is_hard_to_read() {
        use ColorPart as P;
        assert_eq!(warning(P::Text, &[], true), None);
        assert_eq!(
            warning(P::Text, &[P::Window, P::Tabs], true).as_deref(),
            Some("Hard to read on: Window, Tabs")
        );
        // A changed background is told on its own row too.
        assert_eq!(
            warning(P::Window, &[P::Text], true).as_deref(),
            Some("Hard to read on it: Text")
        );
        assert_eq!(warning(P::Window, &[P::Text], false), None);
    }
}
