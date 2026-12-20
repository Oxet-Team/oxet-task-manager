//! Performance Data Helper (PDH) sampling for disk, network, and GPU totals.

use std::collections::HashMap;
use std::mem::size_of;

use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::core::{PCWSTR, PWSTR};

const STATUS_OK: u32 = 0;
const CSTATUS_VALID_DATA: u32 = 0;
const CSTATUS_NEW_DATA: u32 = 1;

const DISK_PATH: &str = r"\PhysicalDisk(_Total)\% Disk Time";
const NET_BANDWIDTH_PATH: &str = r"\Network Interface(*)\Current Bandwidth";
const NET_BYTES_PATH: &str = r"\Network Interface(*)\Bytes Total/sec";
const GPU_ENGINE_PATH: &str = r"\GPU Engine(*)\Utilization Percentage";
const PROCESS_PRIVATE_WS_PATH: &str = r"\Process(*)\Working Set - Private";
const PROCESS_ID_PATH: &str = r"\Process(*)\ID Process";

/// One PDH collection. Missing counters are represented as `None`.
#[derive(Debug, Clone, Default)]
pub struct PdhSample {
    pub disk_busy_percent: Option<f32>,
    pub network_percent: Option<f32>,
    pub gpu_percent: Option<f32>,
    pub gpu_percent_by_pid: HashMap<u32, f32>,
    pub private_working_set_by_pid: HashMap<u32, u64>,
}

/// Persistent PDH query. The wildcard GPU and network counters are expanded by
/// PDH on every collection, so new adapters and engine instances are picked up
/// without rebuilding the query.
pub struct PdhSampler {
    query: PDH_HQUERY,
    disk: Option<PDH_HCOUNTER>,
    net_bandwidth: Option<PDH_HCOUNTER>,
    net_bytes: Option<PDH_HCOUNTER>,
    gpu: Option<PDH_HCOUNTER>,
    process_private_ws: Option<PDH_HCOUNTER>,
    process_id: Option<PDH_HCOUNTER>,
}

impl PdhSampler {
    /// Open the query and prime rate counters. Returns `None` if PDH itself is
    /// unavailable; individual missing counters simply yield `None` values.
    pub fn new() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: `query` is valid writable memory; a null data source means a
        // live query, and the query is closed in `Drop`.
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status != STATUS_OK || query.is_invalid() {
            return None;
        }

        let sampler = Self {
            query,
            disk: add_counter(query, DISK_PATH),
            net_bandwidth: add_counter(query, NET_BANDWIDTH_PATH),
            net_bytes: add_counter(query, NET_BYTES_PATH),
            gpu: add_counter(query, GPU_ENGINE_PATH),
            process_private_ws: add_counter(query, PROCESS_PRIVATE_WS_PATH),
            process_id: add_counter(query, PROCESS_ID_PATH),
        };

        // SAFETY: `query` is a live PDH query handle.
        let _ = unsafe { PdhCollectQueryData(query) };

        Some(sampler)
    }

    pub fn sample(&mut self) -> PdhSample {
        // SAFETY: `query` is a live PDH query handle.
        if unsafe { PdhCollectQueryData(self.query) } != STATUS_OK {
            return PdhSample::default();
        }

        let disk_busy_percent = self
            .disk
            .and_then(read_scalar)
            .map(|value| value.clamp(0.0, 100.0) as f32);

        let network_percent = network_utilization(self.net_bandwidth, self.net_bytes);

        let (gpu_percent, gpu_percent_by_pid) = match self.gpu {
            Some(counter) => gpu_utilization(counter),
            None => (None, HashMap::new()),
        };

        let private_working_set_by_pid =
            process_private_working_set(self.process_private_ws, self.process_id);

        PdhSample {
            disk_busy_percent,
            network_percent,
            gpu_percent,
            gpu_percent_by_pid,
            private_working_set_by_pid,
        }
    }
}

fn process_private_working_set(
    private_ws_counter: Option<PDH_HCOUNTER>,
    id_counter: Option<PDH_HCOUNTER>,
) -> HashMap<u32, u64> {
    let (Some(private_ws_counter), Some(id_counter)) = (private_ws_counter, id_counter) else {
        return HashMap::new();
    };

    let pids_by_instance: HashMap<String, u32> = read_array(id_counter)
        .into_iter()
        .filter_map(|(name, value)| {
            (value >= 0.0).then_some((name.to_ascii_lowercase(), value.round() as u32))
        })
        .collect();

    let mut values = HashMap::new();
    for (name, bytes) in read_array(private_ws_counter) {
        if let Some(pid) = pids_by_instance.get(&name.to_ascii_lowercase())
            && bytes >= 0.0
        {
            values.insert(*pid, bytes.round() as u64);
        }
    }
    values
}

impl Drop for PdhSampler {
    fn drop(&mut self) {
        // SAFETY: The query is live, owned by this sampler, and closed once.
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

fn add_counter(query: PDH_HQUERY, path: &str) -> Option<PDH_HCOUNTER> {
    let wide = wide_string(path);
    let mut counter = PDH_HCOUNTER::default();
    // SAFETY: The counter path is a valid nul-terminated UTF-16 string for the
    // duration of the call and `counter` is valid writable memory.
    let status = unsafe { PdhAddEnglishCounterW(query, PCWSTR(wide.as_ptr()), 0, &mut counter) };
    (status == STATUS_OK && !counter.is_invalid()).then_some(counter)
}

fn read_scalar(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut value = PDH_FMT_COUNTERVALUE::default();
    // SAFETY: `counter` belongs to a live query and `value` is writable.
    let status = unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value) };
    if status != STATUS_OK || !is_valid_cstatus(value.CStatus) {
        return None;
    }
    // SAFETY: `PDH_FMT_DOUBLE` was requested, so the double union field is active.
    let data = unsafe { value.Anonymous.doubleValue };
    data.is_finite().then_some(data)
}

fn read_array(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    let mut buffer_size = 0u32;
    let mut item_count = 0u32;

    // SAFETY: A null item buffer asks PDH for the required buffer size.
    let status = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buffer_size,
            &mut item_count,
            None,
        )
    };
    if status != PDH_MORE_DATA || buffer_size == 0 || item_count == 0 {
        return Vec::new();
    }

    let item_size = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    let capacity = (buffer_size as usize).div_ceil(item_size) + 1;
    let mut buffer = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); capacity];
    let mut actual_size = (capacity * item_size) as u32;

    // SAFETY: The buffer holds at least `actual_size` bytes and PDH writes at
    // most `item_count` items into it.
    let status = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut actual_size,
            &mut item_count,
            Some(buffer.as_mut_ptr()),
        )
    };
    if status != STATUS_OK {
        return Vec::new();
    }

    let count = (item_count as usize).min(capacity);
    let mut values = Vec::with_capacity(count);
    for item in &buffer[..count] {
        if !is_valid_cstatus(item.FmtValue.CStatus) {
            continue;
        }
        // SAFETY: `PDH_FMT_DOUBLE` was requested, so the double union field is active.
        let value = unsafe { item.FmtValue.Anonymous.doubleValue };
        if !value.is_finite() || item.szName.0.is_null() {
            continue;
        }
        // SAFETY: PDH returns a valid nul-terminated UTF-16 instance name that
        // lives as long as `buffer`.
        let name = unsafe { pwstr_to_string(item.szName) };
        values.push((name, value));
    }
    values
}

fn is_valid_cstatus(status: u32) -> bool {
    status == CSTATUS_VALID_DATA || status == CSTATUS_NEW_DATA
}

fn network_utilization(
    bandwidth_counter: Option<PDH_HCOUNTER>,
    bytes_counter: Option<PDH_HCOUNTER>,
) -> Option<f32> {
    let bandwidth_counter = bandwidth_counter?;
    let bytes_counter = bytes_counter?;

    let bandwidths: HashMap<String, f64> = read_array(bandwidth_counter)
        .into_iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value))
        .collect();

    let mut max_percent: Option<f32> = None;
    for (name, bytes_per_sec) in read_array(bytes_counter) {
        let Some(&bandwidth) = bandwidths.get(&name.to_ascii_lowercase()) else {
            continue;
        };
        if bandwidth <= 0.0 || bytes_per_sec < 0.0 {
            continue;
        }
        let percent = ((bytes_per_sec * 8.0 / bandwidth) * 100.0).clamp(0.0, 100.0) as f32;
        max_percent = Some(max_percent.map_or(percent, |current| current.max(percent)));
    }
    max_percent
}

fn gpu_utilization(counter: PDH_HCOUNTER) -> (Option<f32>, HashMap<u32, f32>) {
    let mut by_pid: HashMap<u32, f32> = HashMap::new();
    let mut by_engine: HashMap<String, f32> = HashMap::new();

    for (instance, value) in read_array(counter) {
        let Some((pid, engine)) = parse_gpu_instance(&instance) else {
            continue;
        };
        let value = value.max(0.0) as f32;
        *by_pid.entry(pid).or_default() += value;
        *by_engine.entry(engine).or_default() += value;
    }

    for value in by_pid.values_mut() {
        *value = value.clamp(0.0, 100.0);
    }

    // Task Manager's overall GPU figure tracks the busiest engine rather than
    // the sum of every engine on the adapter.
    let overall = by_engine
        .values()
        .copied()
        .fold(0.0_f32, f32::max)
        .clamp(0.0, 100.0);

    (Some(overall), by_pid)
}

/// Parse `pid_1234_luid_0x..._eng_0_engtype_3d` into the owning PID and the
/// engine key shared by all processes using that engine.
fn parse_gpu_instance(instance: &str) -> Option<(u32, String)> {
    let rest = instance.strip_prefix("pid_")?;
    let (pid, engine) = rest.split_once('_')?;
    let pid = pid.parse::<u32>().ok()?;
    Some((pid, engine.to_ascii_lowercase()))
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Convert a valid nul-terminated UTF-16 pointer into a `String`.
///
/// # Safety
/// `pointer` must be null or point to a nul-terminated UTF-16 buffer that stays
/// valid for the duration of the call.
unsafe fn pwstr_to_string(pointer: PWSTR) -> String {
    if pointer.0.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    // SAFETY: Caller guarantees a nul-terminated buffer.
    while unsafe { *pointer.0.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: The loop above established `len` valid UTF-16 code units.
    let units = unsafe { std::slice::from_raw_parts(pointer.0, len) };
    String::from_utf16_lossy(units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gpu_engine_instances() {
        let (pid, engine) = parse_gpu_instance(
            "pid_13232_luid_0x00000000_0x0000f0f0_phys_0_eng_7_engtype_videoencode",
        )
        .expect("instance should parse");
        assert_eq!(pid, 13232);
        assert_eq!(
            engine,
            "luid_0x00000000_0x0000f0f0_phys_0_eng_7_engtype_videoencode"
        );
        assert!(parse_gpu_instance("not_a_gpu_instance").is_none());
        assert!(parse_gpu_instance("pid_notanumber_luid_0").is_none());
    }

    #[test]
    fn pdh_sampler_can_be_constructed_and_sampled() {
        let Some(mut sampler) = PdhSampler::new() else {
            // PDH itself should exist on Windows, but do not fail a test on an
            // unusual environment where performance counters are disabled.
            return;
        };
        let _first = sampler.sample();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let second = sampler.sample();
        if let Some(disk) = second.disk_busy_percent {
            assert!((0.0..=100.0).contains(&disk));
        }
        if let Some(gpu) = second.gpu_percent {
            assert!((0.0..=100.0).contains(&gpu));
        }
    }
}
