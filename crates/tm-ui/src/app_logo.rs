//! Keeps the logo in the Windows accent color: in the tab bar, on the window
//! and taskbar, and on the user's own shortcuts.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use gpui::{AnyElement, Context, IntoElement, RenderImage, Styled, Window, img, px};

use crate::SpikeApp;
use crate::logo::{BRAND, pixels};
use crate::shortcuts::{pins_changed_at, recolor_later, take_recolored};

/// Size in the tab bar.
const SIDE: f32 = 32.0;
/// Reading the color is cheap, but the window may be drawn many times a second.
const CHECK_EVERY: Duration = Duration::from_secs(2);

pub(crate) struct AppLogo {
    accent: u32,
    scale: f32,
    image: Arc<RenderImage>,
    checked: Instant,
    /// When a taskbar pin was last added or removed.
    pins: Option<SystemTime>,
    #[cfg(windows)]
    _icons: Option<windows_icon::WindowIcons>,
}

/// Windows stores colors as alpha, blue, green, red.
fn from_windows(color: u32) -> u32 {
    (color & 0xff) << 16 | color & 0xff00 | (color >> 16) & 0xff
}

impl SpikeApp {
    /// Draw the logo again if the accent color or the screen changed.
    pub(crate) fn update_logo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scale = window.scale_factor();
        let checked = self
            .logo
            .as_ref()
            .is_some_and(|logo| logo.scale == scale && logo.checked.elapsed() < CHECK_EVERY);
        if checked {
            return;
        }
        let accent = accent_color().unwrap_or(BRAND);
        let pins = pins_changed_at();
        if let Some(logo) = &mut self.logo {
            logo.checked = Instant::now();
            if logo.pins != pins {
                // Oxet may just have been pinned.
                logo.pins = pins;
                recolor_later(accent);
            }
            if logo.accent == accent && logo.scale == scale {
                #[cfg(windows)]
                if take_recolored() {
                    // A taskbar may have read the pin before it had its color.
                    // PixelPerch reads it again when the window has a new icon.
                    let renderer = cx.svg_renderer();
                    if let Some(icons) = windows_icon::WindowIcons::set(window, &renderer, accent) {
                        logo._icons = Some(icons);
                    }
                }
                return;
            }
        }
        let renderer = cx.svg_renderer();
        let Some(image) = pixels(&renderer, accent, (SIDE * scale).round() as u32) else {
            return;
        };
        let recolored = self.logo.as_ref().is_none_or(|logo| logo.accent != accent);
        let logo = AppLogo {
            accent,
            scale,
            image,
            checked: Instant::now(),
            pins,
            #[cfg(windows)]
            _icons: windows_icon::WindowIcons::set(window, &renderer, accent),
        };
        if let Some(old) = self.logo.replace(logo) {
            let _ = window.drop_image(old.image);
        }
        if recolored {
            recolor_later(accent);
        }
    }

    pub(crate) fn logo_image(&self) -> Option<AnyElement> {
        let logo = self.logo.as_ref()?;
        Some(
            img(logo.image.clone())
                .size(px(SIDE))
                .flex_shrink_0()
                .into_any_element(),
        )
    }
}

#[cfg(not(windows))]
pub(crate) fn accent_color() -> Option<u32> {
    None
}

#[cfg(windows)]
pub(crate) fn accent_color() -> Option<u32> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;
    // Development builds can read a color from a file, to try others without
    // changing Windows.
    #[cfg(debug_assertions)]
    if let Some(file) = std::env::var_os("OXET_ACCENT_FILE") {
        let color = std::fs::read_to_string(file).ok()?;
        return u32::from_str_radix(color.trim(), 16).ok();
    }
    let mut color = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: The value is read into a buffer of the size that is passed.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\DWM"),
            w!("AccentColor"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut color).cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then(|| from_windows(color))
}

#[cfg(windows)]
mod windows_icon {
    use gpui::{RenderImage, SvgRenderer, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, DestroyIcon, HICON, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR,
        SM_CXICON, SM_CXSMICON, SendMessageW, WM_SETICON,
    };

    use crate::logo::{icon_bitmap, pixels};

    /// Icons a window uses. They must live as long as it shows them.
    pub(super) struct WindowIcons(Vec<HICON>);

    impl Drop for WindowIcons {
        fn drop(&mut self) {
            for icon in &self.0 {
                // SAFETY: Made by this module and already replaced.
                let _ = unsafe { DestroyIcon(*icon) };
            }
        }
    }

    impl WindowIcons {
        pub(super) fn set(window: &Window, renderer: &SvgRenderer, accent: u32) -> Option<Self> {
            let handle = HasWindowHandle::window_handle(window).ok()?;
            let RawWindowHandle::Win32(handle) = handle.as_raw() else {
                return None;
            };
            let hwnd = HWND(handle.hwnd.get() as *mut _);
            let mut icons = Vec::new();
            for (metric, kind) in [(SM_CXSMICON, ICON_SMALL), (SM_CXICON, ICON_BIG)] {
                // SAFETY: `hwnd` is this app's live window.
                let size = unsafe { GetSystemMetricsForDpi(metric, GetDpiForWindow(hwnd)) };
                let image = pixels(renderer, accent, size.max(16) as u32)?;
                let icon = create(&image)?;
                icons.push(icon);
                // SAFETY: The window only stores the icon, which outlives its
                // use there.
                unsafe {
                    SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(kind as usize)),
                        Some(LPARAM(icon.0 as isize)),
                    )
                };
            }
            Some(Self(icons))
        }
    }

    fn create(image: &RenderImage) -> Option<HICON> {
        let bitmap = icon_bitmap(image)?;
        // SAFETY: The bytes are a complete icon bitmap. 0x30000 is the only
        // version Windows defines.
        unsafe { CreateIconFromResourceEx(&bitmap, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR) }.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_colors_are_read_in_the_right_order() {
        // The default blue as Windows stores it.
        assert_eq!(from_windows(0xffd4_7800), 0x0078d4);
        assert_eq!(from_windows(0xff00_00ff), 0xff0000);
    }
}
