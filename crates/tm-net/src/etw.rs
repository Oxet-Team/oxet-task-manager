//! Per-process network byte accounting from the Windows SystemTraceProvider
//! network TCP/IP events (`SYSTEM_IO_KW_NETWORK`).
//!
//! Starting this real-time system logger session requires administrator access.

use std::mem::size_of;
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_WMI_INSTANCE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL, EVENT_TRACE_CONTROL_FLUSH, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_FLAG_NETWORK_TCPIP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING,
    EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EVENT_TRACE_SYSTEM_LOGGER_MODE,
    EnableTraceEx2, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME,
    ProcessTrace, SYSTEM_IO_KW_NETWORK, StartTraceW, TRACE_LEVEL_VERBOSE, WNODE_FLAG_TRACED_GUID,
};
use windows::core::{GUID, PCWSTR, PWSTR};

use crate::Totals;

/// System IO provider id; `SYSTEM_IO_KW_NETWORK` enables legacy TCP/IP events.
const SYSTEM_IO_PROVIDER: GUID = GUID::from_u128(0x3d5c43e3_0f1c_4202_b817_174c0070dc79);

/// Time for events to arrive after asking for them. They took up to 2 ms when
/// measured; the rest is for slower and busier PCs.
const SETTLE: Duration = Duration::from_millis(30);

static NETWORK_AVAILABLE: AtomicBool = AtomicBool::new(false);
static NETWORK_ERROR: AtomicU32 = AtomicU32::new(0);
static TOTAL_BYTES: LazyLock<Mutex<Totals>> = LazyLock::new(|| Mutex::new(Totals::new()));

fn set_error(code: u32) {
    NETWORK_ERROR.store(code, Ordering::Release);
}

/// A running ETW session that counts TCP/UDP payload bytes per process. Only
/// one can run in a process.
///
/// Dropping it stops the session and joins the processing thread.
pub struct EtwCounter {
    session_name: Vec<u16>,
    thread: Option<JoinHandle<()>>,
}

impl EtwCounter {
    /// Start a real-time ETW session, or return the Windows error. It needs
    /// administrator rights.
    pub fn start(session_name: &str) -> Result<Self, u32> {
        let session_name = wide_string(session_name);
        if let Ok(mut totals) = TOTAL_BYTES.lock() {
            totals.clear();
        }
        set_error(0);
        // A stale session from a previous crash is stopped and replaced.
        set_error(0);
        let first = start_session(&session_name);
        let session = match first {
            Ok(handle) => handle,
            Err(status) if status == ERROR_ALREADY_EXISTS => {
                stop_session(&session_name);
                match start_session(&session_name) {
                    Ok(handle) => handle,
                    Err(status) => return Err(status.0),
                }
            }
            Err(status) => return Err(status.0),
        };

        if let Err(code) = enable_network_provider(session) {
            stop_session(&session_name);
            return Err(code);
        }

        let thread_name = session_name.clone();
        let thread = thread::Builder::new()
            .name("tm-network-etw".into())
            .spawn(move || consume_events(&thread_name))
            .ok();
        if thread.is_none() {
            stop_session(&session_name);
            return Err(1);
        }

        // OpenTraceW failure is reported asynchronously by the consumer thread.
        Ok(Self {
            session_name,
            thread,
        })
    }

    /// Whether the trace is still running.
    pub fn is_counting(&self) -> bool {
        NETWORK_AVAILABLE.load(Ordering::Acquire)
    }

    /// Bytes counted for each PID since the session started, or the Windows
    /// error. Error 0 means it is still starting.
    ///
    /// By itself, Windows hands over events about once a second. Someone who
    /// asks once a second would then see a steady speed jump up and down, so
    /// this first asks for the events so far.
    pub fn totals(&self) -> Result<Totals, u32> {
        if self.is_counting() {
            control_session(&self.session_name, EVENT_TRACE_CONTROL_FLUSH);
            thread::sleep(SETTLE);
        }
        if !NETWORK_AVAILABLE.load(Ordering::Acquire) {
            return Err(NETWORK_ERROR.load(Ordering::Acquire));
        }
        TOTAL_BYTES
            .lock()
            .map(|totals| totals.clone())
            .map_err(|_| 1)
    }
}

impl Drop for EtwCounter {
    fn drop(&mut self) {
        stop_session(&self.session_name);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        NETWORK_AVAILABLE.store(false, Ordering::Release);
    }
}

#[allow(clippy::field_reassign_with_default)]
fn consume_events(session_name: &[u16]) {
    let mut logfile = EVENT_TRACE_LOGFILEW::default();
    logfile.LoggerName = PWSTR(session_name.as_ptr() as *mut u16);
    // SAFETY: The union field selected matches the documented real-time
    // `EVENT_RECORD` consumer mode.
    logfile.Anonymous1.ProcessTraceMode =
        PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    // SAFETY: The callback is valid for the lifetime of the process and only
    // uses its argument during the call.
    logfile.Anonymous2.EventRecordCallback = Some(network_event_callback);

    // SAFETY: `logfile` points to a valid session name and callback for the
    // duration of `OpenTraceW`.
    let handle = unsafe { OpenTraceW(&mut logfile as *mut EVENT_TRACE_LOGFILEW) };
    if handle.Value == u64::MAX {
        let code = unsafe { windows::Win32::Foundation::GetLastError() }.0;
        set_error(if code == 0 { 1 } else { code });
        stop_session(session_name);
        return;
    }

    set_error(0);
    NETWORK_AVAILABLE.store(true, Ordering::Release);
    // SAFETY: `handle` is a live trace handle; `ProcessTrace` blocks until the
    // session is stopped and then returns.
    let _ = unsafe { ProcessTrace(slice::from_ref(&handle), None, None) };
    // Something else stopped the trace, unless this counter is being dropped.
    // Either way it will not count again.
    set_error(ERROR_WMI_INSTANCE_NOT_FOUND.0);
    NETWORK_AVAILABLE.store(false, Ordering::Release);

    // SAFETY: The trace handle was returned by `OpenTraceW` and has not been
    // closed yet.
    let _ = unsafe { CloseTrace(handle) };
}

/// Callback invoked by ETW on the processing thread for every event.
unsafe extern "system" fn network_event_callback(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    // SAFETY: ETW guarantees a valid EVENT_RECORD for the duration of the
    // callback.
    let record = unsafe { &*record };
    // SystemTraceProvider network events are classic events: the operation
    // (send/receive TCP/UDP v4/v6) is in Opcode and EventDescriptor.Id is zero.
    let id = u16::from(record.EventHeader.EventDescriptor.Opcode);
    let data_len = record.UserDataLength as usize;
    if record.UserData.is_null() || data_len < 8 {
        return;
    }
    // SAFETY: The payload pointer is valid for `UserDataLength` bytes during
    // the callback.
    let data = unsafe { slice::from_raw_parts(record.UserData as *const u8, data_len) };

    let Some(byte_count) = parse_network_payload(id, data) else {
        return;
    };
    if let Ok(mut totals) = TOTAL_BYTES.lock() {
        let entry = totals.entry(byte_count.pid).or_default();
        *entry = entry.saturating_add(byte_count.bytes);
    }
}

struct NetworkBytes {
    pid: u32,
    bytes: u64,
}

/// Parse the fixed-layout payload shared by the TCP/UDP data events:
/// `PID: u32`, `size: u32`, `daddr`, `saddr`.
fn parse_network_payload(event_id: u16, data: &[u8]) -> Option<NetworkBytes> {
    let address_len = match event_id {
        10 | 11 | 42 | 43 => 4usize,
        26 | 27 | 58 | 59 => 16usize,
        _ => return None,
    };
    let addresses_start = 8usize;
    let addresses_end = addresses_start + address_len * 2;
    if data.len() < addresses_end {
        return None;
    }

    let pid = u32::from_le_bytes(data[0..4].try_into().ok()?);
    let bytes = u32::from_le_bytes(data[4..8].try_into().ok()?) as u64;
    if pid == 0 || bytes == 0 {
        return None;
    }

    let destination = &data[addresses_start..addresses_start + address_len];
    let source = &data[addresses_start + address_len..addresses_end];
    if is_loopback(destination) || is_loopback(source) {
        return None;
    }

    Some(NetworkBytes { pid, bytes })
}

fn is_loopback(address: &[u8]) -> bool {
    match address.len() {
        4 => address == [127, 0, 0, 1] || address[0] == 127,
        16 => {
            let prefix_is_zero = address[..15].iter().all(|&byte| byte == 0);
            let is_v6_loopback = prefix_is_zero && address[15] == 1;
            let is_v4_mapped = address[..10].iter().all(|&byte| byte == 0)
                && address[10] == 0xff
                && address[11] == 0xff
                && (address[12] == 127);
            is_v6_loopback || is_v4_mapped
        }
        _ => false,
    }
}

fn start_session(session_name: &[u16]) -> Result<CONTROLTRACE_HANDLE, WIN32_ERROR> {
    let mut properties = TracePropertiesBuffer::new(session_name);
    let mut handle = CONTROLTRACE_HANDLE::default();
    // SAFETY: `handle` is writable, `session_name` is nul-terminated UTF-16,
    // and `properties` is a correctly sized, aligned buffer.
    let status = unsafe {
        StartTraceW(
            &mut handle as *mut CONTROLTRACE_HANDLE,
            PCWSTR(session_name.as_ptr()),
            properties.as_mut_ptr(),
        )
    };
    if status.0 == 0 {
        Ok(handle)
    } else {
        Err(status)
    }
}

fn enable_network_provider(session: CONTROLTRACE_HANDLE) -> Result<(), u32> {
    // SAFETY: `session` is a live trace session handle and the provider GUID is
    // a valid static value.
    let status = unsafe {
        EnableTraceEx2(
            session,
            &SYSTEM_IO_PROVIDER as *const GUID,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            TRACE_LEVEL_VERBOSE as u8,
            SYSTEM_IO_KW_NETWORK,
            0,
            0,
            None,
        )
    };
    if status.0 == 0 { Ok(()) } else { Err(status.0) }
}

fn stop_session(session_name: &[u16]) {
    control_session(session_name, EVENT_TRACE_CONTROL_STOP);
}

fn control_session(session_name: &[u16], control: EVENT_TRACE_CONTROL) {
    let mut properties = TracePropertiesBuffer::new(session_name);
    // SAFETY: The session handle is null (lookup by name), the name is valid
    // UTF-16, and `properties` is a correctly sized buffer.
    let status = unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(session_name.as_ptr()),
            properties.as_mut_ptr(),
            control,
        )
    };
    // ERROR_MORE_DATA means it worked but the properties buffer was too small
    // for all returned strings; ERROR_WMI_INSTANCE_NOT_FOUND (4201) means the
    // session has already stopped. Both are fine.
    let _ = status;
}

struct TracePropertiesBuffer {
    words: Vec<u64>,
}

impl TracePropertiesBuffer {
    fn new(session_name: &[u16]) -> Self {
        let header_size = size_of::<EVENT_TRACE_PROPERTIES>();
        let total_bytes = header_size + std::mem::size_of_val(session_name);
        let word_count = total_bytes.div_ceil(size_of::<u64>());
        let mut words = vec![0u64; word_count];

        let mut properties = EVENT_TRACE_PROPERTIES::default();
        properties.Wnode.BufferSize = total_bytes as u32;
        properties.Wnode.Guid = session_guid(session_name);
        properties.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        properties.Wnode.ClientContext = 1; // Query performance counter timestamps.
        // With a buffer per processor, Windows holds events back until every
        // processor has caught up, to sort them by time.
        properties.LogFileMode = EVENT_TRACE_REAL_TIME_MODE
            | EVENT_TRACE_SYSTEM_LOGGER_MODE
            | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING;
        properties.MinimumBuffers = 4;
        properties.MaximumBuffers = 32;
        properties.EnableFlags = EVENT_TRACE_FLAG_NETWORK_TCPIP;
        properties.LoggerNameOffset = header_size as u32;
        properties.LogFileNameOffset = 0;

        // SAFETY: `words` is zeroed, 8-byte aligned, and large enough for the
        // properties header and the session name.
        unsafe {
            words
                .as_mut_ptr()
                .cast::<EVENT_TRACE_PROPERTIES>()
                .write(properties);
            let name_destination = (words.as_mut_ptr() as *mut u8)
                .add(header_size)
                .cast::<u16>();
            ptr::copy_nonoverlapping(session_name.as_ptr(), name_destination, session_name.len());
        }

        Self { words }
    }

    fn as_mut_ptr(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        self.words.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>()
    }
}

fn session_guid(session_name: &[u16]) -> GUID {
    let mut low = 0xcbf2_9ce4_8422_2325u64;
    let mut high = 0x8422_2325_cbf2_9ce4u64;
    for unit in session_name.iter().copied().take_while(|&unit| unit != 0) {
        for byte in unit.to_le_bytes() {
            low = (low ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            high = (high ^ u64::from(byte).rotate_left(3)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    GUID::from_u128((u128::from(low) << 64) | u128::from(high))
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_processors_share_the_buffers() {
        // With one per processor, events are held back until the others have
        // caught up, and a steady speed jumps up and down.
        let mut buffer = TracePropertiesBuffer::new(&wide_string("OxetTest"));
        // SAFETY: The buffer starts with initialized properties.
        let properties = unsafe { &*buffer.as_mut_ptr() };
        assert_ne!(
            properties.LogFileMode & EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING,
            0
        );
        // Room for bursts, which one buffer at a time would not have.
        assert!(properties.MinimumBuffers >= 4);
        assert!(properties.MaximumBuffers > properties.MinimumBuffers);
    }

    #[test]
    fn parses_ipv4_tcp_send_and_receive_events() {
        let mut payload = vec![0u8; 16];
        payload[0..4].copy_from_slice(&1234u32.to_le_bytes());
        payload[4..8].copy_from_slice(&1500u32.to_le_bytes());
        payload[8..12].copy_from_slice(&[93, 184, 215, 14]);
        payload[12..16].copy_from_slice(&[192, 168, 1, 20]);

        for id in [10u16, 11, 42, 43] {
            let parsed = parse_network_payload(id, &payload).expect("valid payload");
            assert_eq!(parsed.pid, 1234);
            assert_eq!(parsed.bytes, 1500);
        }
    }

    #[test]
    fn parses_ipv6_payload_and_ignores_loopback_and_unknown_events() {
        let mut payload = vec![0u8; 40];
        payload[0..4].copy_from_slice(&77u32.to_le_bytes());
        payload[4..8].copy_from_slice(&512u32.to_le_bytes());
        payload[8] = 0x20;
        payload[9] = 0x01;
        payload[39] = 2;
        let parsed = parse_network_payload(26, &payload).expect("valid IPv6 payload");
        assert_eq!(parsed.pid, 77);
        assert_eq!(parsed.bytes, 512);

        // IPv6 loopback destination ::1.
        payload[8..24].fill(0);
        payload[23] = 1;
        assert!(parse_network_payload(26, &payload).is_none());

        // Event 12 is a connection event, not a byte-count event.
        payload[8..24].fill(0x20);
        assert!(parse_network_payload(12, &payload).is_none());

        // Truncated payloads are rejected.
        assert!(parse_network_payload(10, &payload[..12]).is_none());
    }

    #[test]
    fn rejects_zero_pid_zero_bytes_and_loopback() {
        let mut payload = vec![0u8; 16];
        payload[4..8].copy_from_slice(&10u32.to_le_bytes());
        payload[8..12].copy_from_slice(&[8, 8, 8, 8]);
        payload[12..16].copy_from_slice(&[10, 0, 0, 5]);
        assert!(parse_network_payload(10, &payload).is_none()); // pid 0

        payload[0..4].copy_from_slice(&1u32.to_le_bytes());
        payload[4..8].copy_from_slice(&0u32.to_le_bytes());
        assert!(parse_network_payload(10, &payload).is_none()); // zero bytes

        payload[4..8].copy_from_slice(&10u32.to_le_bytes());
        payload[8..12].copy_from_slice(&[127, 0, 0, 1]);
        assert!(parse_network_payload(10, &payload).is_none()); // loopback
    }
}
