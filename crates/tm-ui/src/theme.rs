//! Theme mapping for the custom-drawn GPUI surfaces.
//!
//! The UI was authored with a dark palette. Dark literals are treated as
//! semantic tokens and mapped to a light palette when the active theme is
//! light. Every color call goes through `rgb` / `rgba` in this module.

use std::cell::Cell;

use gpui::{Rgba, rgb as gpui_rgb, rgba as gpui_rgba};

thread_local! {
    static LIGHT_THEME: Cell<bool> = const { Cell::new(false) };
}

pub fn set_light_theme(light: bool) {
    LIGHT_THEME.with(|cell| cell.set(light));
}

pub fn is_light() -> bool {
    LIGHT_THEME.with(Cell::get)
}

pub fn rgb(hex: u32) -> Rgba {
    gpui_rgb(theme_color(hex))
}

/// `hex` is 0xRRGGBBAA, matching `gpui::rgba`.
pub fn rgba(hex: u32) -> Rgba {
    let alpha = hex & 0xff;
    let base = hex >> 8;
    gpui_rgba((theme_color(base) << 8) | alpha)
}

fn theme_color(hex: u32) -> u32 {
    let light = LIGHT_THEME.with(Cell::get);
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
        0x223247 => 0xdbeafe, // active nav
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
        0x2d6db5 => 0x9cc8f5, // heat top
        0x2f6fb0 => 0x2563eb, // accent button
        0x303030 => 0xe8e8e8, // button / baseline
        0x31363d => 0xd6e6f8, // shortcut row under the mouse
        0x333333 => 0xd0d0d0, // table border
        0x33383c => 0xdbeafe, // selected row
        0x343434 => 0xd0d0d0, // borders / separators
        0x343a40 => 0xd9d9d9, // fallback icon tile
        0x383838 => 0xc8c8c8, // search border
        0x3a3a3a => 0xcfcfcf, // dialog border / separators / hover
        0x3b7dc0 => 0x1d4ed8, // accent button hover
        0x3d6b4f => 0x7bbf8f, // success toast border
        0x3f5266 => 0x6b9fd0, // tile hover border
        0x3f6f9f => 0x86a9cc, // active flat button border
        0x3fc7a4 => 0x0f8a72, // disk accent
        0x4a4a4a => 0xb2c3d6, // resize hover
        0x4c7fb8 => 0x2563eb, // focus border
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
        0xf0f0f0 => 0x1a1a1a, // primary text
        0xffffff => 0xffffff, // text on accent fills
        _ => hex,
    }
}
