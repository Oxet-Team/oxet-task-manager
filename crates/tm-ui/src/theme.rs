//! Theme mapping for the custom-drawn GPUI surfaces.
//!
//! The UI was authored with a dark palette. Dark literals are treated as
//! semantic tokens and mapped to a light palette when the active theme is
//! light, and to the colors a person chose. Every color call goes through
//! `rgb` / `rgba` in this module.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use gpui::{Rgba, rgb as gpui_rgb, rgba as gpui_rgba};
use tm_core::{ColorPart, channels, contrast, is_bright};

use crate::blend_hex;

/// Text on fills in the accent color.
pub(crate) const ON_ACCENT: u32 = 0xffffff;
/// Lines and marks in the accent color.
pub(crate) const ACCENT_LINE: u32 = 0x4c9be7;
/// Behind the menu item under the pointer.
pub(crate) const MENU_LIT: u32 = 0x3a3a3b;
pub(crate) const WARNING: u32 = 0xf0b24b;

/// Colors by [`ColorPart`]. What is `None` follows from the others.
pub(crate) type Chosen = [Option<u32>; ColorPart::COUNT];
const USUAL: Chosen = [None; ColorPart::COUNT];

thread_local! {
    static LIGHT_THEME: Cell<bool> = const { Cell::new(false) };
    static CHOSEN: Cell<Chosen> = const { Cell::new(USUAL) };
    /// What came out for the chosen colors, so it is worked out once.
    static MIXED: RefCell<HashMap<u32, u32>> = RefCell::default();
}

pub fn set_light_theme(light: bool) {
    if LIGHT_THEME.replace(light) != light {
        MIXED.take();
    }
}

pub fn is_light() -> bool {
    LIGHT_THEME.with(Cell::get)
}

pub(crate) fn set_colors(chosen: Chosen) {
    if CHOSEN.replace(chosen) != chosen {
        MIXED.take();
    }
}

/// Draw something in the usual colors, so it can be read whatever was chosen.
pub(crate) fn in_usual_colors<T>(draw: impl FnOnce() -> T) -> T {
    let chosen = CHOSEN.replace(USUAL);
    let drawn = draw();
    CHOSEN.set(chosen);
    drawn
}

pub fn rgb(hex: u32) -> Rgba {
    gpui_rgb(theme_color(hex))
}

/// A color as it is, such as one that was mixed from themed ones.
pub(crate) fn exact(hex: u32) -> Rgba {
    gpui_rgb(hex)
}

/// `hex` is 0xRRGGBBAA, matching `gpui::rgba`.
pub fn rgba(hex: u32) -> Rgba {
    let alpha = hex & 0xff;
    let base = hex >> 8;
    gpui_rgba((theme_color(base) << 8) | alpha)
}

/// What a color of the dark palette is right now.
pub(crate) fn theme_color(hex: u32) -> u32 {
    let light = is_light();
    let chosen = CHOSEN.get();
    if chosen == USUAL {
        return usual(hex, light);
    }
    MIXED.with_borrow_mut(|mixed| {
        let color = || Palette::new(light, &chosen).color(hex);
        *mixed.entry(hex).or_insert_with(color)
    })
}

/// The color of a part right now, whether it was chosen or not.
pub(crate) fn part_color(part: ColorPart) -> u32 {
    theme_color(token(part))
}

/// The color of the dark palette that a part is.
const fn token(part: ColorPart) -> u32 {
    match part {
        ColorPart::Window => 0x1c1c1c,
        ColorPart::Tabs => 0x171717,
        ColorPart::Tables => 0x1a1a1a,
        ColorPart::Menus => 0x2b2b2b,
        ColorPart::Lines => 0x343434,
        ColorPart::Text => 0xf0f0f0,
        ColorPart::QuietText => 0xb8b8b8,
        ColorPart::Accent => 0x2f6fb0,
        ColorPart::Selected => 0x33383c,
        ColorPart::Usage => 0x2d6db5,
        ColorPart::Status => 0x8fd87b,
        ColorPart::Cpu => 0x4c9be8,
        ColorPart::Ram => 0x9b7bff,
        ColorPart::Disk => 0x3fc7a4,
        ColorPart::Network => 0xf0b24a,
        ColorPart::Gpu => 0xe06c9f,
    }
}

/// The colors of a theme with some of them chosen.
struct Palette {
    light: bool,
    chosen: Chosen,
}

impl Palette {
    /// A bright window goes with the dark texts of the light theme, and the
    /// other way around, whichever theme it was chosen for.
    fn new(light: bool, chosen: &Chosen) -> Self {
        let window = chosen[ColorPart::Window as usize];
        Self {
            light: window.map_or(light, is_bright),
            chosen: *chosen,
        }
    }

    fn usual(&self, hex: u32) -> u32 {
        usual(hex, self.light)
    }

    fn is_usual(&self, parts: &[ColorPart]) -> bool {
        parts
            .iter()
            .all(|part| self.part(*part) == self.usual(token(*part)))
    }

    fn part(&self, part: ColorPart) -> u32 {
        use ColorPart as P;
        if let Some(color) = self.chosen[part as usize] {
            return color;
        }
        match part {
            P::Tabs | P::Tables | P::Menus | P::Lines => self.beside(P::Window, token(part)),
            // The light theme marks it in the accent color.
            P::Selected if self.light && !self.is_usual(&[P::Accent]) => {
                self.tint(P::Tables, self.part(P::Accent), 0.18)
            }
            P::Selected => self.beside(P::Tables, token(part)),
            P::QuietText => self.faded(P::Text, token(part)),
            P::Usage if !self.is_usual(&[P::Accent]) => {
                let strength = if self.light { 0.35 } else { 0.8 };
                self.tint(P::Tables, self.part(P::Accent), strength)
            }
            _ => self.usual(token(part)),
        }
    }

    /// As much brighter or darker than a part as it usually is.
    fn beside(&self, part: ColorPart, hex: u32) -> u32 {
        let from = channels(self.usual(token(part)));
        let to = channels(self.usual(hex));
        let mut color = channels(self.part(part));
        for (channel, (from, to)) in color.iter_mut().zip(from.into_iter().zip(to)) {
            let moved = i16::from(*channel) + i16::from(to) - i16::from(from);
            *channel = moved.clamp(0, 255) as u8;
        }
        let [red, green, blue] = color;
        u32::from_be_bytes([0, red, green, blue])
    }

    /// As much closer to the window than a text as it usually is.
    fn faded(&self, text: ColorPart, hex: u32) -> u32 {
        if self.is_usual(&[text, ColorPart::Window]) {
            return self.usual(hex);
        }
        let green = |hex| f32::from(channels(self.usual(hex))[1]);
        let (from, window) = (green(token(text)), green(token(ColorPart::Window)));
        let strength = (from - green(hex)) / (from - window);
        blend_hex(self.part(text), self.part(ColorPart::Window), strength)
    }

    /// A color over a part, weaker if text could not be read on it.
    fn tint(&self, part: ColorPart, color: u32, strength: f32) -> u32 {
        let (back, text) = (self.part(part), self.part(ColorPart::Text));
        (0..8)
            .map(|step| blend_hex(back, color, strength * (1.0 - step as f32 / 8.0)))
            .find(|tint| contrast(*tint, text) >= 4.5)
            .unwrap_or_else(|| blend_hex(back, color, strength / 8.0))
    }

    /// The accent color, closer to the text color if it could not be seen.
    fn accent_line(&self) -> u32 {
        let (accent, text) = (self.part(ColorPart::Accent), self.part(ColorPart::Text));
        let window = self.part(ColorPart::Window);
        (0..8)
            .map(|step| blend_hex(accent, text, step as f32 / 8.0))
            .find(|line| contrast(*line, window) >= 3.0)
            .unwrap_or(text)
    }

    /// White on a fill in the accent color, or black if that is easier to read.
    fn on_accent(&self) -> u32 {
        let accent = self.part(ColorPart::Accent);
        if contrast(accent, 0xffffff) >= 4.5 {
            0xffffff
        } else {
            0x000000
        }
    }

    fn color(&self, hex: u32) -> u32 {
        use ColorPart as P;
        if let Some(part) = P::ALL.into_iter().find(|part| token(*part) == hex) {
            return self.part(part);
        }
        let accent = || self.part(P::Accent);
        match hex {
            0x1f1f1f | 0x202020 | 0x262b31 | 0x282828 | 0x303030 | 0x31363d => {
                self.beside(P::Window, hex)
            }
            0x181818 | 0x1f2328 | 0x202830 | 0x222222 => self.beside(P::Tabs, hex),
            0x151515 | 0x242424 | 0x252525 | 0x26282b | 0x2d2d2d | 0x343a40 | 0x4a4a4a => {
                self.beside(P::Tables, hex)
            }
            0x262626 | MENU_LIT => self.beside(P::Menus, hex),
            0x2a2a2a | 0x333333 | 0x383838 | 0x3a3a3a | 0x6a6a6a => self.beside(P::Lines, hex),
            0x6f6f6f | 0x8d9aa8 | 0x8e8e8e => self.faded(P::QuietText, hex),
            0x1f2e40 if !self.is_usual(&[P::Tables, P::Usage]) => {
                blend_hex(self.part(P::Tables), self.part(P::Usage), 0.15)
            }
            0xdbeafe if !self.is_usual(&[P::Window, P::Text, P::Accent]) => self.part(P::Text),
            _ if self.is_usual(&[P::Window, P::Accent]) => self.usual(hex),
            0x223247 => self.tint(P::Window, accent(), 0.25),
            0x223248 => self.tint(P::Tabs, accent(), 0.25),
            0x2c4f72 => self.tint(P::Menus, accent(), 0.45),
            0x3b7dc0 | 0x3b82c4 => blend_hex(accent(), self.on_accent(), 0.12),
            0x3f6f9f | 0x3f5266 => blend_hex(self.part(P::Window), self.accent_line(), 0.6),
            ACCENT_LINE | 0x4c7fb8 => self.accent_line(),
            ON_ACCENT => self.on_accent(),
            _ => self.usual(hex),
        }
    }
}

/// What is drawn on what, and how much contrast it needs.
const ON: [(ColorPart, &[ColorPart], f32); 8] = {
    use ColorPart as P;
    [
        (
            P::Text,
            &[
                P::Window,
                P::Tabs,
                P::Tables,
                P::Menus,
                P::Selected,
                P::Usage,
            ],
            4.5,
        ),
        (
            P::QuietText,
            &[P::Window, P::Tabs, P::Tables, P::Menus],
            4.5,
        ),
        (P::Status, &[P::Tables], 4.5),
        (P::Cpu, &[P::Tables], 3.0),
        (P::Ram, &[P::Tables], 3.0),
        (P::Disk, &[P::Tables], 3.0),
        (P::Network, &[P::Tables], 3.0),
        (P::Gpu, &[P::Tables], 3.0),
    ]
};

/// Parts that are hard to tell from this one where they meet.
pub(crate) fn clashes(part: ColorPart) -> Vec<ColorPart> {
    let mut found = Vec::new();
    for (front, backs, needed) in ON {
        for back in backs.iter().copied() {
            let other = match part {
                _ if part == front => back,
                _ if part == back => front,
                _ => continue,
            };
            if contrast(part_color(front), part_color(back)) < needed {
                found.push(other);
            }
        }
    }
    found
}

/// The color in the dark or the light palette.
fn usual(hex: u32, light: bool) -> u32 {
    if !light {
        return hex;
    }
    match hex {
        0x000000 => 0x000000, // modal backdrop
        0x151515 => 0xf8f8f8, // graph background
        0x171717 => 0xededed, // sidebar
        0x181818 => 0xf7f7f7, // resource list / compact tab strip
        0x1a1a1a => 0xffffff, // table, tiles
        0x1c1c1c => 0xf3f3f3, // app background
        0x1f1f1f => 0xf0f0f0, // inactive flat button
        0x1f2328 => 0xeef4fa, // resource list hover
        0x1f2e40 => 0xe8f1fb, // heat base
        0x202020 => 0xffffff, // toolbar, headers, inputs
        0x202830 => 0xe4eef9, // active resource row
        0x222222 => 0xdedede, // sidebar hover
        0x223247 => 0xdbeafe, // switched on
        0x223248 => 0xdbeafe, // active tab
        0x242424 => 0xeaeaea, // table header / memory bar
        0x252525 => 0xe5e5e5, // graph grid
        0x262626 => 0xffffff, // toast
        0x26282b => 0xeef4fa, // process row hover
        0x262b31 => 0xe8eef5, // flat button hover
        0x282828 => 0xffffff, // search field
        0x2a2a2a => 0xdadada, // thin borders
        0x2b2b2b => 0xffffff, // menus / dialogs
        0x2c4f72 => 0xb9d3ee, // disabled accent button
        0x2d2d2d => 0xe8e8e8, // header cell hover
        0x2d6db5 => 0xb6d7fa, // heat top
        0x2f6fb0 => 0x2563eb, // accent button
        0x303030 => 0xe8e8e8, // button / baseline
        0x31363d => 0xd6e6f8, // shortcut row under the mouse
        0x333333 => 0xd0d0d0, // table border
        0x33383c => 0xdbeafe, // selected row
        0x343434 => 0xd0d0d0, // borders / separators
        0x343a40 => 0xd9d9d9, // fallback icon tile
        0x383838 => 0xc8c8c8, // search border
        0x3a3a3a => 0xcfcfcf, // dialog border / separators / hover
        0x3a3a3b => 0xcfcfcf, // menu item hover
        0x3b7dc0 => 0x1d4ed8, // accent button hover
        0x3b82c4 => 0x1d4ed8, // Done button hover
        0x3d6b4f => 0x7bbf8f, // success toast border
        0x3f5266 => 0x6b9fd0, // tile hover border
        0x3f6f9f => 0x86a9cc, // active flat button border
        0x3fc7a4 => 0x0f8a72, // disk accent
        0x4a4a4a => 0xb2c3d6, // resize hover
        0x4c7fb8 => 0x2563eb, // focus border
        0x4c9be7 => 0x1f6fbf, // lines and marks in the accent color
        0x4c9be8 => 0x1f6fbf, // CPU accent
        0x6a6a6a => 0xb0b0b0, // unchecked control border
        0x6f6f6f => 0x9a9a9a, // disabled toolbar text
        0x844545 => 0xd39a9a, // error toast border
        0x8d9aa8 => 0x5d7186, // disabled button text
        0x8e8e8e => 0x666666, // dim text
        0x8fd87b => 0x167a3a, // green status text
        0x9b7bff => 0x6d4bd1, // memory accent
        0xb8b8b8 => 0x444444, // muted text
        0xdbeafe => 0x163a5f, // active nav text
        0xe06c9f => 0xb83272, // GPU accent
        0xf0b24a => 0xb86a00, // network accent
        0xf0b24b => 0xb86a00, // warnings
        0xf0f0f0 => 0x1a1a1a, // primary text
        0xffffff => 0xffffff, // text on accent fills
        _ => hex,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Do something with chosen colors, in the dark or the light theme.
    fn with<T>(light: bool, chosen: &[(ColorPart, u32)], check: impl FnOnce() -> T) -> T {
        let mut colors = USUAL;
        for (part, color) in chosen {
            colors[*part as usize] = Some(*color);
        }
        set_light_theme(light);
        set_colors(colors);
        let result = check();
        set_light_theme(false);
        set_colors(USUAL);
        result
    }

    /// Every color of the palette, from the source above.
    fn tokens() -> Vec<u32> {
        let palette = include_str!("theme.rs")
            .split("fn usual(hex: u32, light: bool)")
            .nth(1)
            .unwrap();
        palette
            .lines()
            .filter_map(|line| line.trim().strip_prefix("0x")?.split_once(" => "))
            .filter_map(|(token, _)| u32::from_str_radix(token, 16).ok())
            .collect()
    }

    /// Every color in the code of the window, with the files they are in.
    #[test]
    fn every_color_in_use_is_in_the_palette() {
        let known = tokens();
        assert!(known.len() > 50);
        for (file, source) in [
            ("network_switch.rs", include_str!("network_switch.rs")),
            ("outside.rs", include_str!("outside.rs")),
            ("own_commands.rs", include_str!("own_commands.rs")),
            ("reveal.rs", include_str!("reveal.rs")),
            ("setup_file.rs", include_str!("setup_file.rs")),
            ("share.rs", include_str!("share.rs")),
            ("skill.rs", include_str!("skill.rs")),
            ("text_field.rs", include_str!("text_field.rs")),
            ("colors.rs", include_str!("colors.rs")),
            ("command_center.rs", include_str!("command_center.rs")),
            ("command_dialog.rs", include_str!("command_dialog.rs")),
            ("customize.rs", include_str!("customize.rs")),
            ("data_table.rs", include_str!("data_table.rs")),
            ("details_page.rs", include_str!("details_page.rs")),
            ("graph_hover.rs", include_str!("graph_hover.rs")),
            ("hidden_parts.rs", include_str!("hidden_parts.rs")),
            ("keyboard.rs", include_str!("keyboard.rs")),
            ("layout_switcher.rs", include_str!("layout_switcher.rs")),
            ("lib.rs", include_str!("lib.rs")),
            ("performance_page.rs", include_str!("performance_page.rs")),
            ("preview_pane.rs", include_str!("preview_pane.rs")),
            ("process_groups.rs", include_str!("process_groups.rs")),
            ("process_parts.rs", include_str!("process_parts.rs")),
            ("process_table.rs", include_str!("process_table.rs")),
            ("scroll_bar.rs", include_str!("scroll_bar.rs")),
            ("search_box.rs", include_str!("search_box.rs")),
            ("services_page.rs", include_str!("services_page.rs")),
            ("startup_page.rs", include_str!("startup_page.rs")),
            ("tab_bar.rs", include_str!("tab_bar.rs")),
            ("toolbar.rs", include_str!("toolbar.rs")),
            ("users_page.rs", include_str!("users_page.rs")),
        ] {
            let source = source.split("#[cfg(test)]").next().unwrap();
            for rest in source.split("0x").skip(1) {
                let digits: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
                // Eight digits have the opacity at the end.
                if matches!(digits.len(), 6 | 8) {
                    let token = u32::from_str_radix(&digits[..6], 16).unwrap();
                    assert!(known.contains(&token), "0x{digits} in {file}");
                }
            }
        }
    }

    #[test]
    fn nothing_changes_until_a_color_is_chosen() {
        for light in [false, true] {
            for token in tokens() {
                // The color a part has anyway.
                let window = usual(0x1c1c1c, light);
                let same = with(light, &[(ColorPart::Window, window)], || theme_color(token));
                assert_eq!(same, usual(token, light), "{token:06x}, light: {light}");
            }
        }
    }

    #[test]
    fn usual_colors_can_be_read() {
        for light in [false, true] {
            for part in ColorPart::ALL {
                let clashes = with(light, &[], || clashes(part));
                assert!(
                    clashes.is_empty(),
                    "{part:?} on {clashes:?}, light: {light}"
                );
            }
        }
    }

    #[test]
    fn a_chosen_color_is_used_as_it_is() {
        for light in [false, true] {
            for part in ColorPart::ALL {
                let shown = with(light, &[(part, 0x123456)], || part_color(part));
                assert_eq!(shown, 0x123456, "{part:?}");
            }
        }
    }

    /// A bright window in the dark theme, and a dark one in the light theme.
    #[test]
    fn the_rest_follows_the_window() {
        for (light, window) in [(false, 0xfdf6e3), (true, 0x101830), (false, 0x101830)] {
            with(light, &[(ColorPart::Window, window)], || {
                for part in ColorPart::ALL {
                    assert_eq!(clashes(part), [], "{part:?} with {window:06x}");
                }
                for part in [ColorPart::Tabs, ColorPart::Tables, ColorPart::Menus] {
                    let color = part_color(part);
                    assert_eq!(is_bright(color), is_bright(window), "{part:?} {color:06x}");
                }
            });
        }
        // Until a part has a color of its own.
        let chosen = [(ColorPart::Window, 0xfdf6e3), (ColorPart::Tables, 0x202020)];
        with(false, &chosen, || {
            assert_eq!(part_color(ColorPart::Tables), 0x202020);
            assert!(!is_bright(theme_color(0x242424)), "the head of a table");
            assert!(is_bright(part_color(ColorPart::Menus)));
        });
    }

    #[test]
    fn buttons_and_marks_follow_the_accent() {
        with(false, &[(ColorPart::Accent, 0xffd000)], || {
            assert!(contrast(theme_color(ON_ACCENT), 0xffd000) > 4.5);
            // Switched on: a dark yellow behind text that can be read.
            let [red, _, blue] = channels(theme_color(0x223247));
            assert!(red > blue);
            assert!(contrast(theme_color(0xdbeafe), theme_color(0x223247)) > 4.5);
            // The graph of the CPU only looks like the accent color.
            assert_eq!(part_color(ColorPart::Cpu), 0x4c9be8);
        });
        with(false, &[(ColorPart::Accent, 0x102040)], || {
            assert_eq!(theme_color(ON_ACCENT), 0xffffff);
        });
    }

    /// Settings lights rows up on the window, whatever color tables have.
    #[test]
    fn lit_rows_of_settings_follow_the_window() {
        for part in [ColorPart::Tables, ColorPart::Selected] {
            with(true, &[(part, 0x0a7a5b)], || {
                let lit = theme_color(0x31363d);
                assert!(contrast(part_color(ColorPart::Text), lit) > 4.5, "{part:?}");
            });
        }
    }

    #[test]
    fn hard_to_read_is_told_for_both_colors() {
        let chosen = [(ColorPart::Text, 0x404040), (ColorPart::Tables, 0x303030)];
        with(false, &chosen, || {
            assert!(clashes(ColorPart::Text).contains(&ColorPart::Tables));
            assert!(clashes(ColorPart::Tables).contains(&ColorPart::Text));
            assert!(in_usual_colors(|| clashes(ColorPart::Text)).is_empty());
            assert!(!clashes(ColorPart::Text).is_empty(), "only while drawing");
        });
        with(false, &[(ColorPart::Gpu, 0x202020)], || {
            assert_eq!(clashes(ColorPart::Gpu), [ColorPart::Tables]);
        });
    }
}
