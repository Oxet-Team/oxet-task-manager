//! Native Windows startup app enumeration and enable/disable toggling.
//!
//! Reads and writes the same Registry keys and `StartupApproved` records that
//! Windows Task Manager uses, so changes stay in sync both ways.

use std::collections::HashMap;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tm_core::{
    ActionResult, StartupAppSnapshot, StartupSource, StartupStatus, StartupTarget,
    clean_description,
};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NO_MORE_ITEMS, FILETIME};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE,
    KEY_SET_VALUE, KEY_WOW64_64KEY, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegEnumKeyExW, RegEnumValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::core::{PCWSTR, PWSTR};

use crate::collector::version_info_for_path;

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32_SUBKEY: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_RUN_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_RUN32_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
const APPROVED_FOLDER_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const SYSTEM_APP_DATA_SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
const REPOSITORY_PACKAGES_SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

/// Cached startup app catalog refreshed periodically while the tab is active.
pub struct StartupCatalog {
    apps: Vec<StartupAppSnapshot>,
    last_refresh: Option<Instant>,
}

impl Default for StartupCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl StartupCatalog {
    pub fn new() -> Self {
        Self {
            apps: Vec::new(),
            last_refresh: None,
        }
    }

    pub fn snapshot(&mut self) -> Vec<StartupAppSnapshot> {
        let due = self
            .last_refresh
            .map(|last| last.elapsed() >= Duration::from_secs(1))
            .unwrap_or(true);
        if due {
            self.apps = enumerate_startup_apps();
            self.last_refresh = Some(Instant::now());
        }
        self.apps.clone()
    }
}

/// Enable or disable a Windows startup app in sync with Windows Task Manager.
pub fn set_startup_app_enabled(
    target: &StartupTarget,
    display_name: &str,
    enabled: bool,
) -> ActionResult {
    let label = if display_name.is_empty() {
        target.entry.as_str()
    } else {
        display_name
    };
    let result = match target.source {
        StartupSource::PackagedTask => set_packaged_task_enabled(&target.entry, label, enabled),
        source => set_approved_entry_enabled(source, &target.entry, label, enabled),
    };
    match result {
        Ok(()) => ActionResult::success(if enabled {
            format!("Enabled {label} at startup.")
        } else {
            format!("Disabled {label} at startup.")
        }),
        Err(message) => ActionResult::error(message),
    }
}

fn enumerate_startup_apps() -> Vec<StartupAppSnapshot> {
    let mut apps = Vec::new();

    collect_run_key(
        HKEY_CURRENT_USER,
        RUN_SUBKEY,
        APPROVED_RUN_SUBKEY,
        StartupSource::CurrentUserRun,
        &mut apps,
    );
    collect_run_key(
        HKEY_CURRENT_USER,
        RUN32_SUBKEY,
        APPROVED_RUN32_SUBKEY,
        StartupSource::CurrentUserRun32,
        &mut apps,
    );
    collect_run_key(
        HKEY_LOCAL_MACHINE,
        RUN_SUBKEY,
        APPROVED_RUN_SUBKEY,
        StartupSource::AllUsersRun,
        &mut apps,
    );
    collect_run_key(
        HKEY_LOCAL_MACHINE,
        RUN32_SUBKEY,
        APPROVED_RUN32_SUBKEY,
        StartupSource::AllUsersRun32,
        &mut apps,
    );

    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        collect_startup_folder(
            &dir,
            HKEY_CURRENT_USER,
            APPROVED_FOLDER_SUBKEY,
            StartupSource::CurrentUserFolder,
            &mut apps,
        );
    }
    if let Ok(program_data) = std::env::var("ProgramData") {
        let dir =
            PathBuf::from(program_data).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        collect_startup_folder(
            &dir,
            HKEY_LOCAL_MACHINE,
            APPROVED_FOLDER_SUBKEY,
            StartupSource::AllUsersFolder,
            &mut apps,
        );
    }

    collect_packaged_tasks(&mut apps);

    apps.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.target.cmp(&b.target))
    });
    apps
}

fn collect_run_key(
    root: HKEY,
    run_subkey: &str,
    approved_subkey: &str,
    source: StartupSource,
    out: &mut Vec<StartupAppSnapshot>,
) {
    let entries = read_string_values(root, run_subkey);
    if entries.is_empty() {
        return;
    }
    let approved = read_approved_map(root, approved_subkey);
    for (value_name, raw_command) in entries {
        let command = raw_command.trim().to_string();
        if command.is_empty() {
            continue;
        }
        let status = approved
            .get(&value_name.to_ascii_lowercase())
            .copied()
            .unwrap_or(StartupStatus::Enabled);
        let executable_path = extract_executable_path(&command);
        let info = executable_path
            .as_deref()
            .map(version_info_for_path)
            .unwrap_or_default();
        let name = info
            .description
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| value_name.clone());
        let publisher = info.publisher.unwrap_or_default();
        out.push(StartupAppSnapshot {
            target: StartupTarget {
                source,
                entry: value_name,
            },
            name,
            publisher,
            status,
            command,
            executable_path,
        });
    }
}

fn collect_startup_folder(
    dir: &Path,
    approved_root: HKEY,
    approved_subkey: &str,
    source: StartupSource,
    out: &mut Vec<StartupAppSnapshot>,
) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let approved = read_approved_map(approved_root, approved_subkey);
    for item in read_dir.flatten() {
        let path = item.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let status = approved
            .get(&file_name.to_ascii_lowercase())
            .copied()
            .unwrap_or(StartupStatus::Enabled);
        let full_path = path.to_string_lossy().into_owned();
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file_name);
        let info = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            version_info_for_path(&full_path)
        } else {
            Default::default()
        };
        let name = info
            .description
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| stem.to_string());
        let publisher = info.publisher.unwrap_or_default();
        out.push(StartupAppSnapshot {
            target: StartupTarget {
                source,
                entry: file_name.to_string(),
            },
            name,
            publisher,
            status,
            command: full_path.clone(),
            executable_path: Some(full_path),
        });
    }
}

#[derive(Debug, Clone)]
struct PackageMeta {
    full_name: String,
    display_name: String,
    root_folder: Option<String>,
}

fn collect_packaged_tasks(out: &mut Vec<StartupAppSnapshot>) {
    let families = list_subkeys(HKEY_CURRENT_USER, SYSTEM_APP_DATA_SUBKEY);
    if families.is_empty() {
        return;
    }
    let packages = read_installed_packages();
    for family in families {
        let family_path = format!(r"{SYSTEM_APP_DATA_SUBKEY}\{family}");
        let tasks = list_subkeys(HKEY_CURRENT_USER, &family_path);
        for task_id in tasks {
            let task_path = format!(r"{family_path}\{task_id}");
            let Some(state) = read_dword_value(HKEY_CURRENT_USER, &task_path, "State") else {
                continue;
            };
            // Match Task Manager: only show installed packages.
            let Some(meta) = packages.get(&family.to_ascii_lowercase()) else {
                continue;
            };
            let status = parse_packaged_state(state);
            let manifest = meta.root_folder.as_deref().and_then(|root| {
                std::fs::read_to_string(Path::new(root).join("AppxManifest.xml")).ok()
            });

            let raw_name = if !meta.display_name.is_empty() {
                meta.display_name.clone()
            } else {
                manifest
                    .as_deref()
                    .and_then(|xml| extract_xml_tag(xml, "DisplayName"))
                    .unwrap_or_default()
            };
            let resolved_name = resolve_package_string(&meta.full_name, &raw_name)
                .and_then(|text| clean_description(&text))
                .unwrap_or_else(|| package_fallback_name(&family));

            let raw_publisher = manifest
                .as_deref()
                .and_then(|xml| extract_xml_tag(xml, "PublisherDisplayName"))
                .unwrap_or_default();
            let publisher = resolve_package_string(&meta.full_name, &raw_publisher)
                .and_then(|text| clean_description(&text))
                .unwrap_or_default();

            let executable_path = manifest
                .as_deref()
                .and_then(|xml| extract_startup_task_executable(xml, &task_id))
                .and_then(|rel| {
                    meta.root_folder
                        .as_deref()
                        .map(|root| Path::new(root).join(rel).to_string_lossy().into_owned())
                })
                .filter(|path| Path::new(path).is_file())
                .or_else(|| meta.root_folder.clone());

            let entry = format!(r"{family}\{task_id}");
            out.push(StartupAppSnapshot {
                target: StartupTarget {
                    source: StartupSource::PackagedTask,
                    entry: entry.clone(),
                },
                name: resolved_name,
                publisher,
                status,
                command: entry,
                executable_path,
            });
        }
    }
}

fn read_installed_packages() -> HashMap<String, PackageMeta> {
    let mut by_family = HashMap::new();
    for full_name in list_subkeys(HKEY_CURRENT_USER, REPOSITORY_PACKAGES_SUBKEY) {
        let Some(family) = family_from_full_name(&full_name) else {
            continue;
        };
        let key_path = format!(r"{REPOSITORY_PACKAGES_SUBKEY}\{full_name}");
        let display_name =
            read_string_value(HKEY_CURRENT_USER, &key_path, "DisplayName").unwrap_or_default();
        let root_folder = read_string_value(HKEY_CURRENT_USER, &key_path, "PackageRootFolder")
            .filter(|path| !path.is_empty());
        by_family.insert(
            family.to_ascii_lowercase(),
            PackageMeta {
                full_name,
                display_name,
                root_folder,
            },
        );
    }
    by_family
}

/// Convert `<Name>_<Version>_<Arch>_<ResourceId>_<PublisherId>` to `<Name>_<PublisherId>`.
fn family_from_full_name(full_name: &str) -> Option<String> {
    let (name, _) = full_name.split_once('_')?;
    let (_, publisher_id) = full_name.rsplit_once('_')?;
    if name.is_empty() || publisher_id.is_empty() {
        return None;
    }
    Some(format!("{name}_{publisher_id}"))
}

fn package_fallback_name(family: &str) -> String {
    let base = family.split('_').next().unwrap_or(family);
    base.rsplit('.').next().unwrap_or(base).to_string()
}

fn resolve_package_string(full_name: &str, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.to_ascii_lowercase().starts_with("ms-resource:") {
        return Some(trimmed.to_string());
    }
    let pkg_name = full_name.split('_').next().unwrap_or(full_name);
    let rest = &trimmed["ms-resource:".len()..];
    let candidates = if rest.starts_with("//") {
        vec![format!("@{{{full_name}?{trimmed}}}")]
    } else {
        let key = rest.trim_start_matches('/');
        vec![
            format!("@{{{full_name}?ms-resource://{pkg_name}/Resources/{key}}}"),
            format!("@{{{full_name}?ms-resource://{pkg_name}/{key}}}"),
            format!("@{{{full_name}?{trimmed}}}"),
        ]
    };
    for source in candidates {
        if let Some(resolved) = load_indirect_string(&source)
            && !resolved.is_empty()
        {
            return Some(resolved);
        }
    }
    None
}

fn load_indirect_string(source: &str) -> Option<String> {
    let wide = wide_string(source);
    let mut buffer = vec![0u16; 512];
    // SAFETY: `wide` is nul-terminated UTF-16 and `buffer` has 512 writable u16s.
    let result = unsafe { SHLoadIndirectString(PCWSTR(wide.as_ptr()), &mut buffer, None) };
    if result.is_err() {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)?;
    let value = xml[start..start + end].trim();
    (!value.is_empty()).then(|| decode_xml_entities(value))
}

fn extract_startup_task_executable(xml: &str, task_id: &str) -> Option<String> {
    let mut search = xml;
    while let Some(pos) = search.find("StartupTask") {
        let rest = &search[pos..];
        let tag_end = rest.find('>')?;
        let tag = &rest[..tag_end];
        if tag.contains(task_id) {
            // Find the enclosing <Extension ... Executable="..."> or <Application Executable="...">
            let before = &xml[..xml.len() - rest.len()];
            if let Some(exe) = last_xml_attr(before, "Executable") {
                return Some(exe);
            }
        }
        search = &rest[tag_end + 1..];
    }
    None
}

fn last_xml_attr(haystack: &str, attr: &str) -> Option<String> {
    let needle = format!(r#"{attr}=""#);
    let pos = haystack.rfind(&needle)? + needle.len();
    let end = haystack[pos..].find('"')?;
    let val = haystack[pos..pos + end].trim();
    (!val.is_empty()).then(|| val.to_string())
}

fn decode_xml_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn set_approved_entry_enabled(
    source: StartupSource,
    entry: &str,
    label: &str,
    enabled: bool,
) -> Result<(), String> {
    let (root, subkey) = match source {
        StartupSource::CurrentUserRun => (HKEY_CURRENT_USER, APPROVED_RUN_SUBKEY),
        StartupSource::CurrentUserRun32 => (HKEY_CURRENT_USER, APPROVED_RUN32_SUBKEY),
        StartupSource::AllUsersRun => (HKEY_LOCAL_MACHINE, APPROVED_RUN_SUBKEY),
        StartupSource::AllUsersRun32 => (HKEY_LOCAL_MACHINE, APPROVED_RUN32_SUBKEY),
        StartupSource::CurrentUserFolder => (HKEY_CURRENT_USER, APPROVED_FOLDER_SUBKEY),
        StartupSource::AllUsersFolder => (HKEY_LOCAL_MACHINE, APPROVED_FOLDER_SUBKEY),
        StartupSource::PackagedTask => unreachable!(),
    };
    let wide_subkey = wide_string(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `wide_subkey` is nul-terminated UTF-16 and `hkey` is closed before return.
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(wide_subkey.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut hkey,
            None,
        )
    };
    if status.is_err() {
        return Err(registry_write_error(label, source.requires_admin(), status));
    }
    let filetime = if enabled {
        FILETIME::default()
    } else {
        // SAFETY: Win32 returns the current UTC system time as a FILETIME.
        unsafe { GetSystemTimeAsFileTime() }
    };
    let bytes = encode_approved_bytes(enabled, filetime.dwLowDateTime, filetime.dwHighDateTime);
    let wide_entry = wide_string(entry);
    // SAFETY: `hkey` is a live registry key handle opened with KEY_SET_VALUE.
    let write_status = unsafe {
        RegSetValueExW(
            hkey,
            PCWSTR(wide_entry.as_ptr()),
            Some(0),
            REG_BINARY,
            Some(&bytes),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if write_status.is_err() {
        return Err(registry_write_error(
            label,
            source.requires_admin(),
            write_status,
        ));
    }
    Ok(())
}

fn set_packaged_task_enabled(entry: &str, label: &str, enabled: bool) -> Result<(), String> {
    let subkey = format!(r"{SYSTEM_APP_DATA_SUBKEY}\{entry}");
    let wide_subkey = wide_string(&subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `wide_subkey` is nul-terminated UTF-16 and `hkey` is closed before return.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_subkey.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if status.is_err() {
        return Err(format!("Could not open startup settings for {label}."));
    }

    if let Some(current) = read_dword_from_handle(hkey, "State")
        && !parse_packaged_state(current).can_toggle()
    {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return Err(format!(
            "{label} is controlled by system policy and cannot be changed here."
        ));
    }

    let new_state: u32 = if enabled { 2 } else { 1 };
    let write_state = write_dword_to_handle(hkey, "State", new_state);
    if write_state.is_ok() && enabled {
        let _ = write_dword_to_handle(hkey, "UserEnabledStartupOnce", 1);
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if write_state.is_err() {
        return Err(format!("Could not update startup status for {label}."));
    }
    Ok(())
}

fn registry_write_error(
    label: &str,
    requires_admin: bool,
    status: windows::Win32::Foundation::WIN32_ERROR,
) -> String {
    if status == ERROR_ACCESS_DENIED && requires_admin {
        format!(
            "Access denied changing {label}. Run Oxet Task Manager as administrator to change all-users startup apps."
        )
    } else if status == ERROR_ACCESS_DENIED {
        format!("Access denied changing {label}.")
    } else {
        format!("Could not update {label} (error {}).", status.0)
    }
}

fn parse_approved_status(bytes: &[u8]) -> StartupStatus {
    match bytes.first().copied() {
        // Windows Task Manager uses even first bytes (0x02, 0x06) for Enabled
        // and odd first bytes (0x03, 0x07) for Disabled.
        Some(first) if first % 2 == 1 => StartupStatus::Disabled,
        _ => StartupStatus::Enabled,
    }
}

fn encode_approved_bytes(enabled: bool, low_datetime: u32, high_datetime: u32) -> [u8; 12] {
    if enabled {
        [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    } else {
        let lo = low_datetime.to_le_bytes();
        let hi = high_datetime.to_le_bytes();
        [
            3, 0, 0, 0, lo[0], lo[1], lo[2], lo[3], hi[0], hi[1], hi[2], hi[3],
        ]
    }
}

fn parse_packaged_state(state: u32) -> StartupStatus {
    match state {
        2 => StartupStatus::Enabled,
        3 => StartupStatus::DisabledByPolicy,
        4 => StartupStatus::EnabledByPolicy,
        _ => StartupStatus::Disabled,
    }
}

/// Extract the executable path from a Windows `Run` registry command line.
fn extract_executable_path(command: &str) -> Option<String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let candidate = rest[..end].trim();
        return (!candidate.is_empty()).then(|| candidate.to_string());
    }
    // Unquoted paths may contain spaces (e.g. `C:\Program Files\App\App.exe --flag`).
    // Check progressively shorter prefixes ending at whitespace, preferring an existing file.
    if Path::new(trimmed).is_file() {
        return Some(trimmed.to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    for ext in [".exe", ".bat", ".cmd", ".vbs", ".msc", ".lnk"] {
        if let Some(idx) = lower.find(ext) {
            let end = idx + ext.len();
            let after = trimmed.as_bytes().get(end).copied();
            if after.is_none() || after.is_some_and(|b| b.is_ascii_whitespace()) {
                return Some(trimmed[..end].trim().to_string());
            }
        }
    }
    trimmed
        .split_whitespace()
        .next()
        .filter(|part| !part.is_empty())
        .map(str::to_string)
}

fn read_approved_map(root: HKEY, subkey: &str) -> HashMap<String, StartupStatus> {
    let mut map = HashMap::new();
    let Some(hkey) = open_key_read(root, subkey) else {
        return map;
    };
    let mut index = 0u32;
    let mut name_buf = vec![0u16; 512];
    let mut data_buf = vec![0u8; 64];
    loop {
        let mut name_len = name_buf.len() as u32;
        let mut data_len = data_buf.len() as u32;
        let mut value_type = 0u32;
        let status = unsafe {
            RegEnumValueW(
                hkey,
                index,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut value_type),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        index += 1;
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status.is_err() {
            continue;
        }
        if REG_VALUE_TYPE(value_type) == REG_BINARY && data_len > 0 {
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let status = parse_approved_status(&data_buf[..data_len as usize]);
            map.insert(name.to_ascii_lowercase(), status);
        }
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    map
}

fn read_string_values(root: HKEY, subkey: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(hkey) = open_key_read(root, subkey) else {
        return out;
    };
    let mut index = 0u32;
    let mut name_buf = vec![0u16; 512];
    let mut data_buf = vec![0u8; 4096];
    loop {
        let mut name_len = name_buf.len() as u32;
        let mut data_len = data_buf.len() as u32;
        let mut value_type = 0u32;
        let status = unsafe {
            RegEnumValueW(
                hkey,
                index,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut value_type),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        index += 1;
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status.is_err() {
            continue;
        }
        let kind = REG_VALUE_TYPE(value_type);
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            continue;
        }
        let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let mut value = utf16_bytes_to_string(&data_buf[..data_len as usize]);
        if kind == REG_EXPAND_SZ || value.contains('%') {
            value = expand_env(&value);
        }
        if !name.is_empty() && !value.is_empty() {
            out.push((name, value));
        }
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

fn list_subkeys(root: HKEY, subkey: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(hkey) = open_key_read(root, subkey) else {
        return out;
    };
    let mut index = 0u32;
    let mut name_buf = vec![0u16; 512];
    loop {
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                hkey,
                index,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                None,
                None,
            )
        };
        index += 1;
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status.is_err() {
            continue;
        }
        let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        if !name.is_empty() {
            out.push(name);
        }
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

fn read_string_value(root: HKEY, subkey: &str, name: &str) -> Option<String> {
    let hkey = open_key_read(root, subkey)?;
    let wide_name = wide_string(name);
    let mut value_type = REG_VALUE_TYPE::default();
    let mut len = 0u32;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&mut value_type),
            None,
            Some(&mut len),
        )
    };
    if status.is_err() || len == 0 || (value_type != REG_SZ && value_type != REG_EXPAND_SZ) {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&mut value_type),
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if status.is_err() {
        return None;
    }
    let mut text = utf16_bytes_to_string(&buf[..len as usize]);
    if value_type == REG_EXPAND_SZ {
        text = expand_env(&text);
    }
    Some(text)
}

fn read_dword_value(root: HKEY, subkey: &str, name: &str) -> Option<u32> {
    let hkey = open_key_read(root, subkey)?;
    let value = read_dword_from_handle(hkey, name);
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    value
}

fn read_dword_from_handle(hkey: HKEY, name: &str) -> Option<u32> {
    let wide_name = wide_string(name);
    let mut value_type = REG_VALUE_TYPE::default();
    let mut value = 0u32;
    let mut len = size_of::<u32>() as u32;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&mut value_type),
            Some(&mut value as *mut u32 as *mut u8),
            Some(&mut len),
        )
    };
    (status.is_ok() && value_type == REG_DWORD && len == size_of::<u32>() as u32).then_some(value)
}

fn write_dword_to_handle(
    hkey: HKEY,
    name: &str,
    value: u32,
) -> windows::Win32::Foundation::WIN32_ERROR {
    let wide_name = wide_string(name);
    let bytes = value.to_le_bytes();
    unsafe {
        RegSetValueExW(
            hkey,
            PCWSTR(wide_name.as_ptr()),
            Some(0),
            REG_DWORD,
            Some(&bytes),
        )
    }
}

fn open_key_read(root: HKEY, subkey: &str) -> Option<HKEY> {
    let wide = wide_string(subkey);
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wide.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE | KEY_ENUMERATE_SUB_KEYS | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    status.is_ok().then_some(hkey)
}

fn expand_env(raw: &str) -> String {
    let wide = wide_string(raw);
    let needed = unsafe { ExpandEnvironmentStringsW(PCWSTR(wide.as_ptr()), None) };
    if needed == 0 {
        return raw.to_string();
    }
    let mut buf = vec![0u16; needed as usize];
    let written = unsafe { ExpandEnvironmentStringsW(PCWSTR(wide.as_ptr()), Some(&mut buf)) };
    if written == 0 {
        return raw.to_string();
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn utf16_bytes_to_string(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&chunk| u16::from_le_bytes(chunk))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_encodes_startup_approved_blobs() {
        assert_eq!(parse_approved_status(&[]), StartupStatus::Enabled);
        assert_eq!(
            parse_approved_status(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            StartupStatus::Enabled
        );
        assert_eq!(
            parse_approved_status(&[0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            StartupStatus::Enabled
        );
        assert_eq!(
            parse_approved_status(&[0x03, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]),
            StartupStatus::Disabled
        );
        assert_eq!(
            parse_approved_status(&[0x07, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]),
            StartupStatus::Disabled
        );

        let enabled = encode_approved_bytes(true, 123, 456);
        assert_eq!(enabled, [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(parse_approved_status(&enabled), StartupStatus::Enabled);

        let disabled = encode_approved_bytes(false, 0x0403_0201, 0x0807_0605);
        assert_eq!(disabled, [3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(parse_approved_status(&disabled), StartupStatus::Disabled);
    }

    #[test]
    fn parses_packaged_startup_states() {
        assert_eq!(parse_packaged_state(0), StartupStatus::Disabled);
        assert_eq!(parse_packaged_state(1), StartupStatus::Disabled);
        assert_eq!(parse_packaged_state(2), StartupStatus::Enabled);
        assert_eq!(parse_packaged_state(3), StartupStatus::DisabledByPolicy);
        assert_eq!(parse_packaged_state(4), StartupStatus::EnabledByPolicy);
        assert!(!StartupStatus::DisabledByPolicy.can_toggle());
        assert!(StartupStatus::Disabled.can_toggle());
    }

    #[test]
    fn extracts_executable_paths_from_run_commands() {
        assert_eq!(
            extract_executable_path(
                r#""C:\Program Files\Mozilla Firefox\firefox.exe" -os-autostart"#
            ),
            Some(r"C:\Program Files\Mozilla Firefox\firefox.exe".to_string())
        );
        assert_eq!(
            extract_executable_path(
                r"C:\Program Files\Cloudflare\Cloudflare WARP\Cloudflare WARP.exe"
            ),
            Some(r"C:\Program Files\Cloudflare\Cloudflare WARP\Cloudflare WARP.exe".to_string())
        );
        assert_eq!(
            extract_executable_path(r"C:\WINDOWS\system32\SecurityHealthSystray.exe"),
            Some(r"C:\WINDOWS\system32\SecurityHealthSystray.exe".to_string())
        );
    }

    #[test]
    fn parses_package_family_and_manifest_tags() {
        assert_eq!(
            family_from_full_name("Microsoft.WindowsTerminal_1.25.3551.0_x64__8wekyb3d8bbwe"),
            Some("Microsoft.WindowsTerminal_8wekyb3d8bbwe".to_string())
        );
        let xml = "<Package><Properties><DisplayName>My &amp; App</DisplayName><PublisherDisplayName>Acme Corp</PublisherDisplayName></Properties></Package>";
        assert_eq!(
            extract_xml_tag(xml, "DisplayName").as_deref(),
            Some("My & App")
        );
        assert_eq!(
            extract_xml_tag(xml, "PublisherDisplayName").as_deref(),
            Some("Acme Corp")
        );
    }

    #[test]
    fn enumerates_startup_apps_without_panicking() {
        let mut catalog = StartupCatalog::new();
        let apps = catalog.snapshot();
        // Every entry has a non-empty name and entry key.
        for app in &apps {
            assert!(!app.name.is_empty());
            assert!(!app.target.entry.is_empty());
        }
    }
}
