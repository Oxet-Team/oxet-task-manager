//! Oxet's shortcuts in the accent color.
//!
//! Windows reads a shortcut's icon from a file, and notices a new color only
//! when the file has a new name. So there is one icon file per color in the
//! user's own settings folder, and only the user's own shortcuts are changed.
//! The shared ones from the installer keep the Oxet color. In the Start menu a
//! personal shortcut takes the place of the shared one.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const PREFIX: &str = "logo-";
const SHORTCUT: &str = "Oxet Task Manager.lnk";

fn icon_name(accent: u32) -> String {
    format!("{PREFIX}{accent:06x}.ico")
}

/// Whether a file in the settings folder is one of these icons.
fn is_own_icon(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(PREFIX)?.strip_suffix(".ico"))
        .is_some_and(|color| color.len() == 6 && color.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Whether a shortcut may get the new icon: it opens this program and does not
/// have an icon the user chose.
fn may_recolor(target: &Path, icon: &Path, exe: &Path) -> bool {
    let same = |a: &Path, b: &Path| a.as_os_str().eq_ignore_ascii_case(b.as_os_str());
    let plain = icon.as_os_str().is_empty() || same(icon, exe) || is_own_icon(icon);
    same(target, exe) && plain
}

/// Set when shortcuts got another icon, until [`take_recolored`].
static RECOLORED: AtomicBool = AtomicBool::new(false);

/// Whether shortcuts got another icon since the last call.
pub(crate) fn take_recolored() -> bool {
    RECOLORED.swap(false, Ordering::Relaxed)
}

#[cfg(not(windows))]
pub(crate) fn recolor_later(_accent: u32) {}

#[cfg(not(windows))]
pub(crate) fn pins_changed_at() -> Option<std::time::SystemTime> {
    None
}

#[cfg(windows)]
pub use on_windows::create_desktop_shortcut;
#[cfg(windows)]
pub(crate) use on_windows::{pins_changed_at, recolor_later};

#[cfg(windows)]
mod on_windows {
    use super::{Ordering, Path, PathBuf, RECOLORED, SHORTCUT, icon_name, may_recolor};
    use crate::app_logo::accent_color;
    use crate::logo::{BRAND, icon_file};
    use gpui::SvgRenderer;
    use std::sync::Arc;
    use std::time::SystemTime;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IPersistFile, STGM, STGM_READ, STGM_READWRITE,
    };
    use windows::Win32::UI::Shell::{
        FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_RoamingAppData,
        IShellLinkW, KF_FLAG_DEFAULT, SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify,
        SHGetKnownFolderPath, ShellLink,
    };
    use windows::core::{GUID, Interface, PCWSTR, Result};

    /// COM for the current thread.
    struct Com;

    impl Com {
        fn start() -> Option<Self> {
            // SAFETY: Balanced by `CoUninitialize` when this is dropped.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
                .is_ok()
                .then_some(Self)
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: Only exists after a successful start on this thread.
            unsafe { CoUninitialize() };
        }
    }

    fn wide(path: &Path) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    fn folder(id: &GUID) -> Option<PathBuf> {
        // SAFETY: Returns a NUL-terminated string that is freed once.
        unsafe {
            let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let text = path.to_string().ok();
            CoTaskMemFree(Some(path.0.cast()));
            text.map(PathBuf::from)
        }
    }

    struct Shortcut {
        link: IShellLinkW,
        path: PathBuf,
    }

    impl Shortcut {
        fn new(path: PathBuf) -> Result<Self> {
            // SAFETY: COM is started on this thread by the callers.
            let link = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
            Ok(Self { link, path })
        }

        fn open(path: PathBuf, mode: STGM) -> Result<Self> {
            let shortcut = Self::new(path)?;
            let name = wide(&shortcut.path);
            // SAFETY: `name` is NUL-terminated and outlives the call.
            unsafe {
                shortcut
                    .link
                    .cast::<IPersistFile>()?
                    .Load(PCWSTR(name.as_ptr()), mode)
            }?;
            Ok(shortcut)
        }

        fn target(&self) -> Option<PathBuf> {
            let mut buffer = [0u16; 1024];
            // SAFETY: The buffer is passed with its length.
            unsafe { self.link.GetPath(&mut buffer, std::ptr::null_mut(), 0) }.ok()?;
            Some(from_wide(&buffer))
        }

        fn icon(&self) -> PathBuf {
            let (mut buffer, mut index) = ([0u16; 1024], 0);
            // SAFETY: The buffer is passed with its length.
            match unsafe { self.link.GetIconLocation(&mut buffer, &mut index) } {
                Ok(()) => from_wide(&buffer),
                Err(_) => PathBuf::new(),
            }
        }

        /// Save with an icon, and with a program if it is a new shortcut.
        fn save(&self, exe: Option<&Path>, icon: &Path) -> Result<()> {
            let (name, icon) = (wide(&self.path), wide(icon));
            // SAFETY: Every string is NUL-terminated and outlives the calls.
            unsafe {
                if let Some(exe) = exe {
                    let exe = wide(exe);
                    self.link.SetPath(PCWSTR(exe.as_ptr()))?;
                }
                self.link.SetIconLocation(PCWSTR(icon.as_ptr()), 0)?;
                self.link
                    .cast::<IPersistFile>()?
                    .Save(PCWSTR(name.as_ptr()), true)?;
                SHChangeNotify(
                    SHCNE_UPDATEITEM,
                    SHCNF_PATHW,
                    Some(name.as_ptr().cast()),
                    None,
                );
            }
            Ok(())
        }
    }

    /// Returns whether a shortcut has another icon now.
    fn give_icon(shortcuts: &[Shortcut], icon: &Path) -> bool {
        let other = shortcuts.iter().filter(|shortcut| shortcut.icon() != icon);
        other
            .filter(|shortcut| shortcut.save(None, icon).is_ok())
            .count()
            > 0
    }

    /// The program a shortcut opens. Only reads it, because a normal user may
    /// not change the shared one.
    fn target_of(path: PathBuf) -> Option<PathBuf> {
        Shortcut::open(path, STGM_READ).ok()?.target()
    }

    fn from_wide(buffer: &[u16]) -> PathBuf {
        let end = buffer.iter().position(|unit| *unit == 0).unwrap_or(0);
        PathBuf::from(String::from_utf16_lossy(&buffer[..end]))
    }

    fn icon_dir() -> Option<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA")?;
        Some(PathBuf::from(base).join("Oxet").join("Task Manager"))
    }

    /// The icon file for a color, made if it is not there yet.
    fn ensure_icon(accent: u32) -> Option<PathBuf> {
        let path = icon_dir()?.join(icon_name(accent));
        if !path.is_file() {
            let bytes = icon_file(&SvgRenderer::new(Arc::new(())), accent)?;
            std::fs::create_dir_all(path.parent()?).ok()?;
            crate::write_safely(&path, &bytes).ok()?;
        }
        Some(path)
    }

    /// Give the user's own shortcuts this color, without holding up the app.
    pub(crate) fn recolor_later(accent: u32) {
        let _ = std::thread::Builder::new()
            .name("tm-shortcuts".into())
            .spawn(move || recolor(accent));
    }

    fn recolor(accent: u32) -> Option<()> {
        let _com = Com::start()?;
        let exe = std::env::current_exe().ok()?;
        let personal = folder(&FOLDERID_Programs)?.join(SHORTCUT);
        let shortcuts: Vec<Shortcut> = own_shortcuts()
            .into_iter()
            .filter_map(|path| Shortcut::open(path, STGM_READWRITE).ok())
            .filter(|shortcut| {
                shortcut
                    .target()
                    .is_some_and(|target| may_recolor(&target, &shortcut.icon(), &exe))
            })
            .collect();
        // Installed for everyone: add a personal one, which Windows shows in
        // place of the shared one.
        let installed = folder(&FOLDERID_CommonPrograms)
            .and_then(|folder| target_of(folder.join(SHORTCUT)))
            .is_some_and(|target| may_recolor(&target, Path::new(""), &exe));
        let missing = installed && !personal.exists();
        if shortcuts.is_empty() && !missing {
            return None;
        }
        // Icons of earlier colors stay. A shortcut that was moved elsewhere
        // may still use one, and the uninstaller removes them.
        let icon = ensure_icon(accent)?;
        if give_icon(&shortcuts, &icon) {
            RECOLORED.store(true, Ordering::Relaxed);
        }
        if missing {
            let _ = Shortcut::new(personal).ok()?.save(Some(&exe), &icon);
        }
        Some(())
    }

    fn pins() -> Option<PathBuf> {
        let roaming = folder(&FOLDERID_RoamingAppData)?;
        Some(roaming.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"))
    }

    /// When something was last pinned to the taskbar or unpinned.
    pub(crate) fn pins_changed_at() -> Option<SystemTime> {
        std::fs::metadata(pins()?).ok()?.modified().ok()
    }

    /// Shortcuts this user can change: Start menu, desktop, and taskbar pins.
    fn own_shortcuts() -> Vec<PathBuf> {
        [
            folder(&FOLDERID_Programs),
            folder(&FOLDERID_Desktop),
            pins(),
        ]
        .into_iter()
        .flatten()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
        })
        .collect()
    }

    /// Put Oxet on this user's desktop. The installer runs this as the user.
    pub fn create_desktop_shortcut() -> bool {
        let create = || {
            let _com = Com::start()?;
            let icon = ensure_icon(accent_color().unwrap_or(BRAND))?;
            let path = folder(&FOLDERID_Desktop)?.join(SHORTCUT);
            let exe = std::env::current_exe().ok()?;
            Shortcut::new(path).ok()?.save(Some(&exe), &icon).ok()
        };
        create().is_some()
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::command_store::tests::Folder;

        #[test]
        fn only_a_shortcut_with_another_icon_is_written() {
            let _com = Com::start().unwrap();
            let folder = Folder::new("give-icon");
            let path = folder.0.join(SHORTCUT);
            let exe = std::env::current_exe().unwrap();
            let shortcut = Shortcut::new(path.clone()).unwrap();
            shortcut.save(Some(&exe), &exe).unwrap();
            let icon = folder.0.join(icon_name(0x0078d4));
            let shortcuts = [Shortcut::open(path.clone(), STGM_READWRITE).unwrap()];
            assert!(give_icon(&shortcuts, &icon));
            assert_eq!(Shortcut::open(path, STGM_READ).unwrap().icon(), icon);
            assert!(!give_icon(&shortcuts, &icon), "it has it already");
        }

        /// A normal user may read the shared shortcut, but not change it.
        #[test]
        fn a_shortcut_that_cannot_be_changed_can_be_read() {
            let _com = Com::start().unwrap();
            let folder = Folder::new("shared-shortcut");
            let path = folder.0.join(SHORTCUT);
            let exe = std::env::current_exe().unwrap();
            Shortcut::new(path.clone())
                .unwrap()
                .save(Some(&exe), &exe)
                .unwrap();
            let read_only = |on: bool| {
                let mut permissions = std::fs::metadata(&path).unwrap().permissions();
                permissions.set_readonly(on);
                std::fs::set_permissions(&path, permissions).unwrap();
            };
            read_only(true);
            let target = target_of(path.clone());
            read_only(false);
            assert!(target.is_some_and(|target| may_recolor(&target, Path::new(""), &exe)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_shortcuts_without_a_chosen_icon_are_changed() {
        let exe = Path::new(r"C:\Program Files\Oxet Task Manager\oxet-task-manager.exe");
        let shouted = PathBuf::from(exe.to_string_lossy().to_uppercase());
        let ours = Path::new(r"C:\Users\me\AppData\Local\Oxet\Task Manager\logo-0078d4.ico");
        for icon in [Path::new(""), exe, shouted.as_path(), ours] {
            assert!(may_recolor(&shouted, icon, exe), "{icon:?}");
        }
        assert!(!may_recolor(exe, Path::new(r"D:\icons\mine.ico"), exe));
        let other = Path::new(r"C:\Tools\oxet-task-manager.exe");
        assert!(!may_recolor(other, Path::new(""), exe));
    }

    #[test]
    fn icons_of_any_color_are_recognized() {
        assert!(is_own_icon(
            Path::new("x").join(icon_name(0x78d4)).as_path()
        ));
        for name in [
            "logo-.ico",
            "logo-mine.ico",
            "ui-state.json",
            "logo-0078d4.png",
        ] {
            assert!(!is_own_icon(Path::new(name)), "{name}");
        }
    }
}
