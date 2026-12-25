//! The Oxet logo: an app window with a live graph. It is a drawing, colored
//! from the Windows accent color, so it is sharp at any size and in any color.

use std::sync::Arc;

use gpui::{DevicePixels, RenderImage, SvgRenderer, SvgSize};

/// Color of the logo where it cannot follow the accent color.
pub(crate) const BRAND: u32 = 0xe05a2b;
/// Sizes below this get a simpler drawing: no shadows, larger shapes.
const DETAILED_FROM: u32 = 40;

/// Colors of the drawing, each from top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Colors {
    back: [u32; 2],
    title_bar: [u32; 2],
    graph: [u32; 2],
}

/// Shades of one accent color. Very dark and very light accents are moved to
/// where the title bar still stands out.
fn colors(accent: u32) -> Colors {
    let Shade { light, chroma, hue } = Shade::of(accent);
    let light = light.clamp(0.52, 0.74);
    let shade = |light: f32, chroma: f32| Shade { light, chroma, hue }.color();
    let dim = (chroma * 0.38).min(0.05);
    Colors {
        back: [shade(0.36, dim), shade(0.25, dim * 0.8)],
        title_bar: [
            shade((light + 0.09).min(0.8), chroma),
            shade(light - 0.03, chroma),
        ],
        graph: [
            shade(0.97, (chroma * 0.15).min(0.02)),
            shade(0.86, (chroma * 0.5).min(0.075)),
        ],
    }
}

/// A color as OKLCH, where equal steps look equal in every hue.
struct Shade {
    light: f32,
    chroma: f32,
    hue: f32,
}

impl Shade {
    fn of(color: u32) -> Self {
        let part = |shift: u32| {
            let value = ((color >> shift) & 0xff) as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = (part(16), part(8), part(0));
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let x = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let y = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        Self {
            light: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            chroma: x.hypot(y),
            hue: y.atan2(x),
        }
    }

    fn color(&self) -> u32 {
        let (y, x) = self.hue.sin_cos();
        let (x, y) = (x * self.chroma, y * self.chroma);
        let l = (self.light + 0.396_337_78 * x + 0.215_803_76 * y).powi(3);
        let m = (self.light - 0.105_561_346 * x - 0.063_854_17 * y).powi(3);
        let s = (self.light - 0.089_484_18 * x - 1.291_485_5 * y).powi(3);
        let part = |value: f32| {
            let value = value.clamp(0.0, 1.0);
            let value = if value <= 0.003_130_8 {
                12.92 * value
            } else {
                1.055 * value.powf(1.0 / 2.4) - 0.055
            };
            (value * 255.0).round() as u32
        };
        part(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s) << 16
            | part(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s) << 8
            | part(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s)
    }
}

/// The drawing for an icon of `size` pixels.
pub(crate) fn svg(accent: u32, size: u32) -> String {
    let Colors {
        back,
        title_bar,
        graph,
    } = colors(accent);
    let small = size < DETAILED_FROM;
    let gradient = |id: &str, [top, bottom]: [u32; 2]| {
        format!(
            r##"<linearGradient id="{id}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#{top:06x}"/><stop offset="1" stop-color="#{bottom:06x}"/></linearGradient>"##
        )
    };
    let gradients = [
        gradient("back", back),
        gradient("bar", title_bar),
        gradient("graph", graph),
    ]
    .concat();
    let (shadow, frame, bar_height, pill) = if small {
        (
            "",
            r#"x="4" y="4" width="248" height="248" rx="56""#,
            82,
            r#"x="42" y="32" width="100" height="28" rx="14""#,
        )
    } else {
        (
            r#"filter="url(#shadow)""#,
            r#"x="16" y="16" width="224" height="224" rx="54""#,
            78,
            r#"x="46" y="38" width="76" height="20" rx="10""#,
        )
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256"><defs>{gradients}<filter id="shadow" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur in="SourceAlpha" stdDeviation="6"/><feOffset dy="3"/><feComponentTransfer result="s"><feFuncA type="linear" slope=".3"/></feComponentTransfer><feMerge><feMergeNode in="s"/><feMergeNode in="SourceGraphic"/></feMerge></filter><clipPath id="frame"><rect {frame}/></clipPath></defs><g clip-path="url(#frame)"><rect width="256" height="256" fill="url(#back)"/><path d="M0 172H52C72 172 70 104 94 104C118 104 114 186 136 186C156 186 154 128 174 128C194 128 194 158 210 158H270V270H0Z" fill="url(#graph)" {shadow}/><rect width="256" height="{bar_height}" fill="url(#bar)" {shadow}/><rect {pill} fill="#fff"/></g></svg>"##
    )
}

/// Pixels of the drawing, as blue, green, red, alpha.
pub(crate) fn pixels(renderer: &SvgRenderer, accent: u32, size: u32) -> Option<Arc<RenderImage>> {
    let drawing = renderer.parse_svg(svg(accent, size).as_bytes()).ok()?;
    let side = DevicePixels(size as i32);
    renderer
        .render_parsed(&drawing, SvgSize::ExactSize(gpui::size(side, side)))
        .ok()
}

/// One size of a Windows icon: a bitmap with an empty mask, from the bottom
/// row up.
pub(crate) fn icon_bitmap(image: &RenderImage) -> Option<Vec<u8>> {
    let side = u32::try_from(image.size(0).width.0).ok()?;
    let pixels = image.as_bytes(0)?;
    let row = side as usize * 4;
    let mask_row = side.div_ceil(32) as usize * 4;
    let mut bytes = Vec::with_capacity(40 + pixels.len() + mask_row * side as usize);
    bytes.extend_from_slice(&40u32.to_le_bytes());
    bytes.extend_from_slice(&side.to_le_bytes());
    // Windows wants the height of the picture and its mask together.
    bytes.extend_from_slice(&(side * 2).to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&32u16.to_le_bytes());
    bytes.resize(40, 0);
    for line in pixels.chunks(row).rev() {
        bytes.extend_from_slice(line);
    }
    bytes.resize(bytes.len() + mask_row * side as usize, 0);
    Some(bytes)
}

fn compressed(image: &RenderImage) -> Option<Vec<u8>> {
    let side = u32::try_from(image.size(0).width.0).ok()?;
    let mut pixels = image.as_bytes(0)?.to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_raw(side, side, pixels)?
        .write_to(&mut bytes, image::ImageFormat::Png)
        .ok()?;
    Some(bytes.into_inner())
}

const FILE_SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

/// An `.ico` file with every size Windows shows.
pub(crate) fn icon_file(renderer: &SvgRenderer, accent: u32) -> Option<Vec<u8>> {
    let bitmaps = FILE_SIZES
        .iter()
        .map(|size| {
            let image = pixels(renderer, accent, *size)?;
            // Large sizes are compressed, as Windows does in its own icons.
            if *size < 128 {
                icon_bitmap(&image)
            } else {
                compressed(&image)
            }
        })
        .collect::<Option<Vec<_>>>()?;
    let mut bytes = vec![0, 0, 1, 0];
    bytes.extend_from_slice(&(FILE_SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * FILE_SIZES.len() as u32;
    for (size, bitmap) in FILE_SIZES.iter().zip(&bitmaps) {
        // 256 is written as 0.
        let side = u8::try_from(*size).unwrap_or(0);
        bytes.extend_from_slice(&[side, side, 0, 0, 1, 0, 32, 0]);
        bytes.extend_from_slice(&(bitmap.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&offset.to_le_bytes());
        offset += bitmap.len() as u32;
    }
    bytes.extend(bitmaps.into_iter().flatten());
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renderer() -> SvgRenderer {
        SvgRenderer::new(Arc::new(()))
    }

    #[test]
    fn the_drawing_fills_an_icon_in_its_own_colors() {
        let image = pixels(&renderer(), 0x0078d4, 32).unwrap();
        assert_eq!(
            image.size(0),
            gpui::size(DevicePixels(32), DevicePixels(32))
        );
        let bytes = image.as_bytes(0).unwrap();
        let at = |x: usize, y: usize| &bytes[(y * 32 + x) * 4..][..4];
        // Corners are empty; the title bar is more blue than red.
        assert_eq!(at(0, 0)[3], 0);
        let bar = at(26, 5);
        assert!(bar[3] == 255 && bar[0] > bar[2]);
    }

    /// The icon in the program file cannot change color, so it is made once.
    /// Run with `UPDATE_ICON=1` after changing the drawing.
    #[test]
    fn the_program_icon_is_this_drawing() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app.ico");
        if std::env::var_os("UPDATE_ICON").is_some() {
            std::fs::write(&path, icon_file(&renderer(), BRAND).unwrap()).unwrap();
        }
        let file = std::fs::read(path).unwrap();
        // Compare the 48 pixel picture. Other processors may round differently.
        let index = FILE_SIZES.iter().position(|size| *size == 48).unwrap();
        let entry = &file[6 + 16 * index..][..16];
        let number = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        let drawn = icon_bitmap(&pixels(&renderer(), BRAND, 48).unwrap()).unwrap();
        let stored = &file[number(12)..][..number(8)];
        assert_eq!(stored.len(), drawn.len());
        assert!(
            stored.iter().zip(&drawn).all(|(a, b)| a.abs_diff(*b) <= 3),
            "app.ico is outdated"
        );
    }

    const ACCENTS: [u32; 9] = [
        BRAND, 0x0078d4, 0x107c10, 0x8764b8, 0xe81123, 0xffb900, 0x7a7574, 0x000000, 0xffffff,
    ];

    /// Relative luminance, as WCAG defines it.
    fn luminance(color: u32) -> f32 {
        let part = |shift: u32| {
            let value = ((color >> shift) & 0xff) as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_accent_color_gives_a_readable_logo() {
        for accent in ACCENTS {
            let colors = colors(accent);
            for bar in colors.title_bar {
                assert!(contrast(bar, 0xffffff) > 1.5, "pill on {accent:06x}");
                assert!(contrast(bar, colors.back[0]) > 1.6, "bar on {accent:06x}");
            }
            for back in colors.back {
                assert!(contrast(colors.graph[1], back) > 5.0, "graph {accent:06x}");
            }
        }
    }

    #[test]
    fn the_title_bar_keeps_the_accent_color() {
        let channel = |color: u32, shift: u32| ((color >> shift) & 0xff) as i32;
        // Blue stays blue and red stays red, not just "some shade".
        let blue = colors(0x0078d4).title_bar[1];
        assert!(channel(blue, 0) > channel(blue, 8) && channel(blue, 8) > channel(blue, 16));
        let red = colors(0xe81123).title_bar[1];
        assert!(channel(red, 16) > channel(red, 8) + 80);
        // Gray has no color to add.
        let gray = colors(0x808080).title_bar[1];
        assert!((channel(gray, 16) - channel(gray, 0)).abs() <= 2);
    }

    #[test]
    fn small_icons_use_the_simple_drawing() {
        assert!(!svg(BRAND, 16).contains(r#"fill="url(#bar)" filter"#));
        assert!(svg(BRAND, 48).contains(r#"fill="url(#bar)" filter"#));
    }
}
