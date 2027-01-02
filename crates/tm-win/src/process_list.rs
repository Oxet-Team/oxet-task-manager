//! The process list Windows keeps, with the numbers of every process.
//!
//! Nothing is opened to read it, so it also covers protected processes and
//! those of other users.

use std::mem::{offset_of, size_of};
use std::ptr;

use windows::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS, SystemProcessInformation,
};
use windows::Win32::Foundation::{NTSTATUS, STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING};
use windows::Win32::Storage::FileSystem::{GetLogicalDrives, QueryDosDeviceW};
use windows::core::{PCWSTR, PWSTR};

/// `SystemProcessIdInformation`.
const SYSTEM_PROCESS_ID_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(88);

/// `SYSTEM_PROCESS_ID_INFORMATION`: the process ID goes in, the name comes out.
#[repr(C)]
struct ImageName {
    pid: usize,
    name: UNICODE_STRING,
}

/// One process. Times and byte counts are totals since it started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListedProcess {
    pub pid: u32,
    pub parent_pid: u32,
    pub session_id: u32,
    pub name: String,
    pub start_time_100ns: u64,
    pub cpu_time_100ns: u64,
    /// `None` for the idle process, which is not a program.
    pub working_set_bytes: Option<u64>,
    pub private_working_set_bytes: Option<u64>,
    pub private_bytes: u64,
    pub paged_pool_bytes: u64,
    pub nonpaged_pool_bytes: u64,
    pub disk_bytes_total: u64,
    pub thread_count: u32,
    pub handle_count: u32,
}

/// `SYSTEM_PROCESS_INFORMATION`. The version in the Windows headers calls most
/// of these fields reserved.
#[repr(C)]
#[derive(Clone, Copy)]
struct RawProcess {
    next_entry_offset: u32,
    thread_count: u32,
    private_working_set: i64,
    hard_fault_count: u32,
    thread_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UNICODE_STRING,
    base_priority: i32,
    pid: usize,
    parent_pid: usize,
    handle_count: u32,
    session_id: u32,
    process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    peak_working_set: usize,
    working_set: usize,
    peak_paged_pool: usize,
    paged_pool: usize,
    peak_nonpaged_pool: usize,
    nonpaged_pool: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operations: i64,
    write_operations: i64,
    other_operations: i64,
    read_bytes: i64,
    write_bytes: i64,
    other_bytes: i64,
}

// The layout every 64-bit Windows uses.
const _: () = {
    assert!(offset_of!(RawProcess, image_name) == 56);
    assert!(offset_of!(RawProcess, pid) == 80);
    assert!(offset_of!(RawProcess, working_set) == 144);
    assert!(size_of::<RawProcess>() == 256);
};

/// Every running process.
pub fn read() -> windows::core::Result<Vec<ListedProcess>> {
    // `u64` keeps the entries aligned.
    let mut buffer: Vec<u64> = Vec::new();
    let mut bytes = 512 * 1024;
    loop {
        buffer.resize(bytes / size_of::<u64>(), 0);
        let mut needed = 0u32;
        // SAFETY: `buffer` is writable for `bytes` bytes, and `needed` is a
        // valid out-pointer.
        let status: NTSTATUS = unsafe {
            NtQuerySystemInformation(
                SystemProcessInformation,
                buffer.as_mut_ptr().cast(),
                bytes as u32,
                &mut needed,
            )
        };
        // The list can grow between two calls, so leave some room.
        if status == STATUS_INFO_LENGTH_MISMATCH && bytes < 64 * 1024 * 1024 {
            bytes = (needed as usize + 64 * 1024).max(bytes * 2) & !7;
            continue;
        }
        status.ok()?;
        return Ok(parse(&buffer, needed as usize));
    }
}

/// When a process started, or `None` when it is not running.
pub fn start_time(pid: u32) -> Option<u64> {
    let listed = read().ok()?;
    let process = listed.iter().find(|process| process.pid == pid)?;
    Some(process.start_time_100ns)
}

/// The program file of a process, without opening the process.
pub fn image_path(pid: u32) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut request = ImageName {
        pid: pid as usize,
        name: UNICODE_STRING {
            Length: 0,
            MaximumLength: size_of_val(&buffer) as u16,
            Buffer: PWSTR(buffer.as_mut_ptr()),
        },
    };
    let mut returned = 0u32;
    // SAFETY: `request` has the layout Windows expects, and the text buffer it
    // points to is writable for `MaximumLength` bytes.
    let status = unsafe {
        NtQuerySystemInformation(
            SYSTEM_PROCESS_ID_INFORMATION,
            (&raw mut request).cast(),
            size_of::<ImageName>() as u32,
            &mut returned,
        )
    };
    status.ok().ok()?;
    let units = usize::from(request.name.Length) / 2;
    let internal = String::from_utf16_lossy(buffer.get(..units)?);
    drive_path(&internal, &drives())
}

/// Drive letters with the internal name of the volume behind each.
fn drives() -> Vec<(char, String)> {
    // SAFETY: Takes no arguments.
    let present = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(index, _)| present & (1 << index) != 0)
        .filter_map(|(_, letter)| {
            let drive = [letter as u16, u16::from(b':'), 0];
            let mut target = [0u16; 512];
            // SAFETY: `drive` is NUL-terminated and `target` is writable.
            let length = unsafe { QueryDosDeviceW(PCWSTR(drive.as_ptr()), Some(&mut target)) };
            let text = target.get(..length as usize)?;
            let end = text.iter().position(|&unit| unit == 0)?;
            (end > 0).then(|| (letter, String::from_utf16_lossy(&text[..end])))
        })
        .collect()
}

/// The path as people know it, from the form Windows uses internally.
fn drive_path(internal: &str, drives: &[(char, String)]) -> Option<String> {
    drives.iter().find_map(|(letter, volume)| {
        let rest = internal.strip_prefix(volume.as_str())?;
        // Volume 1 is not the start of volume 12.
        rest.starts_with('\\').then(|| format!("{letter}:{rest}"))
    })
}

/// Read the entries in the first `length` bytes.
fn parse(buffer: &[u64], length: usize) -> Vec<ListedProcess> {
    let start = buffer.as_ptr().cast::<u8>();
    let length = length.min(size_of_val(buffer));
    let mut processes = Vec::with_capacity(320);
    let mut offset = 0usize;
    while offset + size_of::<RawProcess>() <= length {
        // SAFETY: The whole entry is inside `buffer`, and every bit pattern is
        // a valid `RawProcess`.
        let raw = unsafe { ptr::read_unaligned(start.add(offset).cast::<RawProcess>()) };
        processes.push(listed(&raw, name(&raw.image_name, start, length)));
        if raw.next_entry_offset == 0 {
            break;
        }
        offset += raw.next_entry_offset as usize;
    }
    processes
}

fn listed(raw: &RawProcess, name: String) -> ListedProcess {
    let pid = raw.pid as u32;
    if pid == 0 {
        // Windows counts the unused CPU time as the work of this one.
        return ListedProcess {
            name: "System Idle Process".to_string(),
            thread_count: raw.thread_count,
            ..Default::default()
        };
    }
    ListedProcess {
        pid,
        parent_pid: raw.parent_pid as u32,
        session_id: raw.session_id,
        name,
        start_time_100ns: raw.create_time.max(0) as u64,
        cpu_time_100ns: (raw.kernel_time.max(0) as u64).saturating_add(raw.user_time.max(0) as u64),
        working_set_bytes: Some(raw.working_set as u64),
        private_working_set_bytes: Some(raw.private_working_set.max(0) as u64),
        private_bytes: raw.pagefile_usage as u64,
        paged_pool_bytes: raw.paged_pool as u64,
        nonpaged_pool_bytes: raw.nonpaged_pool as u64,
        disk_bytes_total: (raw.read_bytes.max(0) as u64)
            .saturating_add(raw.write_bytes.max(0) as u64),
        thread_count: raw.thread_count,
        handle_count: raw.handle_count,
    }
}

/// The name, if it lies inside the list as expected.
fn name(text: &UNICODE_STRING, start: *const u8, length: usize) -> String {
    let bytes = usize::from(text.Length);
    let offset = (text.Buffer.0 as usize).wrapping_sub(start as usize);
    let inside = offset.checked_add(bytes).is_some_and(|end| end <= length);
    if text.Buffer.is_null() || !inside {
        return String::new();
    }
    let units: Vec<u16> = (0..bytes / 2)
        // SAFETY: The range was checked against the live buffer above.
        .map(|index| unsafe { ptr::read_unaligned(start.add(offset + index * 2).cast::<u16>()) })
        .collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_off_list_is_not_read_past_its_end() {
        assert!(parse(&[], 0).is_empty());
        assert!(parse(&[0; 8], 64).is_empty());
        // One whole entry that points past the end, and a name outside of it.
        let mut buffer = [0u64; 32];
        buffer[0] = 4096;
        buffer[7] = 20;
        buffer[8] = 0x1000;
        buffer[10] = 77;
        let processes = parse(&buffer, usize::MAX);
        assert_eq!(processes.len(), 1);
        assert_eq!((processes[0].pid, processes[0].name.as_str()), (77, ""));
    }

    #[test]
    fn internal_paths_get_their_drive_letter() {
        let drives = [
            ('C', r"\Device\HarddiskVolume1".to_string()),
            ('D', r"\Device\HarddiskVolume12".to_string()),
        ];
        let path = |internal| drive_path(internal, &drives);
        assert_eq!(
            path(r"\Device\HarddiskVolume12\Tools\a.exe").as_deref(),
            Some(r"D:\Tools\a.exe")
        );
        assert_eq!(
            path(r"\Device\HarddiskVolume1\Windows\b.exe").as_deref(),
            Some(r"C:\Windows\b.exe")
        );
        // No drive letter, another PC, and a name that is no path at all.
        assert_eq!(path(r"\Device\HarddiskVolume3\c.exe"), None);
        assert_eq!(path(r"\Device\Mup\server\share\d.exe"), None);
        assert_eq!(path("MemCompression"), None);
        assert_eq!(path(""), None);
    }

    #[test]
    fn this_program_has_the_path_it_was_started_from() {
        let own = std::env::current_exe().unwrap();
        let path = image_path(std::process::id()).unwrap();
        assert!(path.eq_ignore_ascii_case(own.to_str().unwrap()), "{path}");
        assert_eq!(image_path(4), None);
    }

    #[test]
    fn this_program_is_listed_with_its_name_and_parent() {
        let own = std::env::current_exe().unwrap();
        let processes = read().unwrap();
        let listed = processes
            .iter()
            .find(|process| process.pid == std::process::id())
            .unwrap();
        assert_eq!(listed.name, own.file_name().unwrap().to_str().unwrap());
        assert!(processes.iter().any(|p| p.pid == listed.parent_pid));
        assert!(listed.thread_count > 0 && listed.handle_count > 0);
        assert!(listed.private_working_set_bytes < listed.working_set_bytes);
    }
}
