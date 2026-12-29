//! Colors that people can choose, and whether text can be read on them.

use std::collections::BTreeMap;

/// What usual colors are called in files.
const DEFAULT: &str = "default";

/// A part of Oxet with a color of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ColorPart {
    Window,
    Tabs,
    Tables,
    Menus,
    Lines,
    Text,
    QuietText,
    Accent,
    Selected,
    Usage,
    Status,
    Cpu,
    Ram,
    Disk,
    Network,
    Gpu,
}

impl ColorPart {
    pub const COUNT: usize = 16;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Window,
        Self::Tabs,
        Self::Tables,
        Self::Menus,
        Self::Lines,
        Self::Text,
        Self::QuietText,
        Self::Accent,
        Self::Selected,
        Self::Usage,
        Self::Status,
        Self::Cpu,
        Self::Ram,
        Self::Disk,
        Self::Network,
        Self::Gpu,
    ];

    /// Name in files.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Tabs => "tabs",
            Self::Tables => "tables",
            Self::Menus => "menus",
            Self::Lines => "lines",
            Self::Text => "text",
            Self::QuietText => "quiet_text",
            Self::Accent => "accent",
            Self::Selected => "selected",
            Self::Usage => "usage",
            Self::Status => "status",
            Self::Cpu => "cpu",
            Self::Ram => "ram",
            Self::Disk => "disk",
            Self::Network => "network",
            Self::Gpu => "gpu",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|part| part.id() == id)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Window => "Window",
            Self::Tabs => "Tabs",
            Self::Tables => "Tables and graphs",
            Self::Menus => "Menus and dialogs",
            Self::Lines => "Lines",
            Self::Text => "Text",
            Self::QuietText => "Quieter text",
            Self::Accent => "Accent",
            Self::Selected => "Selected row",
            Self::Usage => "High usage",
            Self::Status => "Status",
            Self::Cpu => "CPU",
            Self::Ram => "RAM",
            Self::Disk => "Disks",
            Self::Network => "Network",
            Self::Gpu => "GPU",
        }
    }

    pub const fn about(self) -> &'static str {
        match self {
            Self::Window => "The background. Tabs, tables, menus and lines follow it.",
            Self::Tabs => "Behind the tabs",
            Self::Tables => "Behind rows, graphs and numbers",
            Self::Menus => "Behind menus, dialogs and the Command center",
            Self::Lines => "Borders and lines between parts",
            Self::Text => "Names and values. Quieter text follows it.",
            Self::QuietText => "Labels, hints and explanations",
            Self::Accent => "Main buttons, what is switched on, and high usage",
            Self::Selected => "Behind the selected row",
            Self::Usage => "Behind numbers in tables, stronger the higher they are",
            Self::Status => "Running services and Efficiency mode",
            Self::Cpu | Self::Ram | Self::Disk | Self::Network | Self::Gpu => "Its graphs",
        }
    }
}

/// Chosen colors of the dark and the light theme, as 0xRRGGBB. The others
/// follow from them or are the usual ones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Colors {
    dark: BTreeMap<ColorPart, u32>,
    light: BTreeMap<ColorPart, u32>,
}

/// Colors in files: by theme, then by part.
pub type ColorEntries = BTreeMap<String, BTreeMap<String, String>>;

impl Colors {
    pub const THEMES: [&'static str; 2] = ["dark", "light"];

    fn theme(&self, light: bool) -> &BTreeMap<ColorPart, u32> {
        if light { &self.light } else { &self.dark }
    }

    fn theme_mut(&mut self, light: bool) -> &mut BTreeMap<ColorPart, u32> {
        if light {
            &mut self.light
        } else {
            &mut self.dark
        }
    }

    pub fn get(&self, light: bool, part: ColorPart) -> Option<u32> {
        self.theme(light).get(&part).copied()
    }

    /// `None` is the usual color.
    pub fn set(&mut self, light: bool, part: ColorPart, color: Option<u32>) {
        let theme = self.theme_mut(light);
        match color {
            Some(color) => theme.insert(part, color & 0xff_ffff),
            None => theme.remove(&part),
        };
    }

    pub fn reset(&mut self, light: bool) {
        self.theme_mut(light).clear();
    }

    pub fn any_changed(&self, light: bool) -> bool {
        !self.theme(light).is_empty()
    }

    /// In the order of [`ColorPart::ALL`].
    pub fn chosen(&self, light: bool) -> [Option<u32>; ColorPart::COUNT] {
        ColorPart::ALL.map(|part| self.get(light, part))
    }

    /// The chosen ones, for files.
    pub fn entries(&self) -> ColorEntries {
        Self::THEMES
            .into_iter()
            .zip([&self.dark, &self.light])
            .filter(|(_, colors)| !colors.is_empty())
            .map(|(theme, colors)| {
                let colors = colors
                    .iter()
                    .map(|(part, color)| (part.id().to_string(), color_text(*color)));
                (theme.to_string(), colors.collect())
            })
            .collect()
    }

    /// These colors with the ones of a file. Others stay as they are, and
    /// what cannot be used is left out.
    pub fn with(&self, entries: &ColorEntries) -> Self {
        let mut next = self.clone();
        for (light, theme) in [(false, "dark"), (true, "light")] {
            for (id, text) in entries.get(theme).into_iter().flatten() {
                if let Some(part) = ColorPart::from_id(id)
                    && let Some(color) = color_entry(text)
                {
                    next.set(light, part, color);
                }
            }
        }
        next
    }
}

/// A color in a file. `Some(None)` is the usual one.
pub fn color_entry(text: &str) -> Option<Option<u32>> {
    if text.trim().eq_ignore_ascii_case(DEFAULT) {
        return Some(None);
    }
    parse_color(text).map(Some)
}

/// "#e05a2b", "e05a2b" or "#e52".
pub fn parse_color(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let color = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(color),
        3 => Some([8, 4, 0].into_iter().fold(0, |all, shift| {
            (all << 8) | (((color >> shift) & 0xf) * 0x11)
        })),
        _ => None,
    }
}

pub fn color_text(color: u32) -> String {
    format!("#{color:06x}")
}

pub const fn channels(color: u32) -> [u8; 3] {
    let [_, red, green, blue] = color.to_be_bytes();
    [red, green, blue]
}

/// How bright a color looks, from 0 to 1.
fn luminance(color: u32) -> f32 {
    let [red, green, blue] = channels(color).map(|channel| {
        let channel = f32::from(channel) / 255.0;
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

/// From 1, which is the same brightness, to 21. Text is easy to read from
/// 4.5 on, and shapes such as graphs can be seen well from 3 on.
pub fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Whether black can be read better on a color than white.
pub fn is_bright(color: u32) -> bool {
    contrast(color, 0) > contrast(color, 0xff_ffff)
}

/// A color as hue, saturation and brightness, each from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsv {
    pub hue: f32,
    pub saturation: f32,
    pub value: f32,
}

impl Hsv {
    pub fn from_color(color: u32) -> Self {
        let [red, green, blue] = channels(color).map(|channel| f32::from(channel) / 255.0);
        let most = red.max(green).max(blue);
        let range = most - red.min(green).min(blue);
        let hue = if range == 0.0 {
            0.0
        } else if most == red {
            ((green - blue) / range).rem_euclid(6.0)
        } else if most == green {
            (blue - red) / range + 2.0
        } else {
            (red - green) / range + 4.0
        };
        Self {
            hue: hue / 6.0,
            saturation: if most == 0.0 { 0.0 } else { range / most },
            value: most,
        }
    }

    pub fn color(self) -> u32 {
        let channel = |shift: f32| {
            let at = (shift + self.hue * 6.0).rem_euclid(6.0);
            let less = self.saturation * at.min(4.0 - at).clamp(0.0, 1.0);
            (self.value * (1.0 - less) * 255.0).round() as u32
        };
        (channel(5.0) << 16) | (channel(3.0) << 8) | channel(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_read_as_people_write_them() {
        assert_eq!(parse_color("#E05a2b"), Some(0xe05a2b));
        assert_eq!(parse_color(" e05a2b "), Some(0xe05a2b));
        assert_eq!(parse_color("#f0a"), Some(0xff00aa));
        for wrong in [
            "", "#", "#12", "#12345", "#1234567", "red", "#+12345", "#12345é",
        ] {
            assert_eq!(parse_color(wrong), None, "{wrong}");
        }
        assert_eq!(color_text(0x00000a), "#00000a");
    }

    #[test]
    fn each_theme_keeps_its_own_colors() {
        let mut colors = Colors::default();
        assert!(colors.entries().is_empty());
        colors.set(false, ColorPart::Accent, Some(0xe05a2b));
        colors.set(true, ColorPart::Text, Some(0x102030));
        assert_eq!(colors.get(true, ColorPart::Accent), None);
        assert_eq!(Colors::default().with(&colors.entries()), colors);
        colors.reset(false);
        assert!(!colors.any_changed(false) && colors.any_changed(true));
    }

    #[test]
    fn a_file_changes_only_the_colors_it_names() {
        let mut colors = Colors::default();
        colors.set(false, ColorPart::Accent, Some(0xe05a2b));
        colors.set(false, ColorPart::Cpu, Some(0x112233));
        let entry = |id: &str, text: &str| (id.to_string(), text.to_string());
        let dark = [
            entry("accent", "default"),
            entry("gpu", "#fff"),
            entry("text", "blue"),
            entry("other", "#000000"),
        ];
        let next = colors.with(&[("dark".to_string(), dark.into())].into());
        assert_eq!(next.get(false, ColorPart::Accent), None);
        assert_eq!(next.get(false, ColorPart::Cpu), Some(0x112233));
        assert_eq!(next.get(false, ColorPart::Gpu), Some(0xffffff));
        assert_eq!(next.get(false, ColorPart::Text), None);
    }

    #[test]
    fn contrast_is_what_the_standard_says() {
        assert!((contrast(0, 0xffffff) - 21.0).abs() < 0.01);
        assert_eq!(contrast(0x123456, 0x123456), 1.0);
        // The usual example of a gray that is just dark enough on white.
        assert!((contrast(0x767676, 0xffffff) - 4.54).abs() < 0.01);
        assert!(is_bright(0xffff00) && !is_bright(0x0000ff));
    }

    #[test]
    fn hue_saturation_and_brightness_give_the_same_color_back() {
        for color in [
            0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0x00ffff, 0xff00ff,
            0xe05a2b, 0x1c1c1c, 0x4c9be8, 0x9b7bff, 0x010203,
        ] {
            assert_eq!(Hsv::from_color(color).color(), color, "{color:06x}");
        }
    }

    #[test]
    fn every_part_has_a_name_of_its_own() {
        for (index, part) in ColorPart::ALL.into_iter().enumerate() {
            assert_eq!(part as usize, index);
            assert_eq!(ColorPart::from_id(part.id()), Some(part));
        }
    }
}
