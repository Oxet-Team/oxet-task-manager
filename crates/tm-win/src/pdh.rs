//! Performance Data Helper (PDH) sampling for system resources and devices.

use std::collections::HashMap;
use std::mem::size_of;

use tm_core::DataNeeds;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW, PdhRemoveCounter,
};
use windows::core::{PCWSTR, PWSTR};

const STATUS_OK: u32 = 0;

const DISK_ACTIVE_PATH: &str = r"\PhysicalDisk(*)\% Disk Time";
const DISK_READ_PATH: &str = r"\PhysicalDisk(*)\Disk Read Bytes/sec";
const DISK_WRITE_PATH: &str = r"\PhysicalDisk(*)\Disk Write Bytes/sec";
const NET_BANDWIDTH_PATH: &str = r"\Network Interface(*)\Current Bandwidth";
const NET_BYTES_PATH: &str = r"\Network Interface(*)\Bytes Total/sec";
const NET_SEND_PATH: &str = r"\Network Interface(*)\Bytes Sent/sec";
const NET_RECEIVE_PATH: &str = r"\Network Interface(*)\Bytes Received/sec";
const GPU_ENGINE_PATH: &str = r"\GPU Engine(*)\Utilization Percentage";
const GPU_DEDICATED_PATH: &str = r"\GPU Adapter Memory(*)\Dedicated Usage";
const GPU_SHARED_PATH: &str = r"\GPU Adapter Memory(*)\Shared Usage";
const CPU_CORE_PATH: &str = r"\Processor(*)\% Processor Time";
const CPU_FREQUENCY_PATH: &str = r"\Processor Information(_Total)\Processor Frequency";
const CPU_PERFORMANCE_PATH: &str = r"\Processor Information(_Total)\% Processor Performance";
const MEM_CACHE_PATH: &str = r"\Memory\Cache Bytes";
const MEM_MODIFIED_PATH: &str = r"\Memory\Modified Page List Bytes";
const MEM_STANDBY_NORMAL_PATH: &str = r"\Memory\Standby Cache Normal Priority Bytes";
const MEM_STANDBY_RESERVE_PATH: &str = r"\Memory\Standby Cache Reserve Bytes";
const MEM_STANDBY_CORE_PATH: &str = r"\Memory\Standby Cache Core Bytes";
const PROCESS_PRIVATE_WS_PATH: &str = r"\Process(*)\Working Set - Private";
const PROCESS_ID_PATH: &str = r"\Process(*)\ID Process";
const ENERGY_POWER_PATH: &str = r"\Energy Meter(*)\Power";

#[derive(Debug, Clone, Default)]
pub struct DiskPdh {
    pub active_percent: Option<f32>,
    pub read_bps: Option<f64>,
    pub write_bps: Option<f64>,
    pub letters: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NetworkPdh {
    pub send_bps: Option<f64>,
    pub receive_bps: Option<f64>,
    pub total_bps: Option<f64>,
    pub bandwidth_bps: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct GpuAdapterPdh {
    pub utilization_percent: Option<f32>,
    pub dedicated_used_bytes: Option<u64>,
    pub shared_used_bytes: Option<u64>,
}

/// Busiest active GPU engine reported by PDH for a single process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessGpuEngine {
    pub luid_key: String,
    pub phys: u32,
    pub engine_type: String,
}

/// One PDH collection. Missing counters are represented as `None`.
#[derive(Debug, Clone, Default)]
pub struct PdhSample {
    pub disk_busy_percent: Option<f32>,
    pub network_percent: Option<f32>,
    pub gpu_percent: Option<f32>,
    pub gpu_percent_by_pid: HashMap<u32, f32>,
    pub gpu_engine_by_pid: HashMap<u32, ProcessGpuEngine>,
    /// Measured CPU package power in watts from `\Energy Meter(*)\Power`.
    pub power_watts: Option<f32>,
    pub private_working_set_by_pid: HashMap<u32, u64>,
    pub disk_instances: HashMap<u32, DiskPdh>,
    pub network_instances: HashMap<String, NetworkPdh>,
    pub gpu_instances: HashMap<String, GpuAdapterPdh>,
    pub per_core_percent: Vec<f32>,
    pub cpu_frequency_mhz: Option<u32>,
    pub cpu_performance_percent: Option<f32>,
    pub memory_cached_bytes: Option<u64>,
    pub memory_modified_bytes: Option<u64>,
    pub memory_standby_bytes: Option<u64>,
}

/// Persistent PDH query. Wildcard counters expand on every collection so new
/// adapters and devices appear without rebuilding the query.
pub struct PdhSampler {
    query: PDH_HQUERY,
    disk_active: Option<PDH_HCOUNTER>,
    disk_read: Option<PDH_HCOUNTER>,
    disk_write: Option<PDH_HCOUNTER>,
    net_bandwidth: Option<PDH_HCOUNTER>,
    net_total: Option<PDH_HCOUNTER>,
    net_send: Option<PDH_HCOUNTER>,
    net_receive: Option<PDH_HCOUNTER>,
    gpu: Option<PDH_HCOUNTER>,
    gpu_dedicated: Option<PDH_HCOUNTER>,
    gpu_shared: Option<PDH_HCOUNTER>,
    cpu_core: Option<PDH_HCOUNTER>,
    cpu_frequency: Option<PDH_HCOUNTER>,
    cpu_performance: Option<PDH_HCOUNTER>,
    mem_cache: Option<PDH_HCOUNTER>,
    mem_modified: Option<PDH_HCOUNTER>,
    mem_standby_normal: Option<PDH_HCOUNTER>,
    mem_standby_reserve: Option<PDH_HCOUNTER>,
    mem_standby_core: Option<PDH_HCOUNTER>,
    process_private_ws: Option<PDH_HCOUNTER>,
    process_id: Option<PDH_HCOUNTER>,
    energy_power: Option<PDH_HCOUNTER>,
    needs: DataNeeds,
    /// Query collections since each group of counters was added.
    gpu_collections: u32,
    private_ram_collections: u32,
    power_collections: u32,
}

impl PdhSampler {
    pub fn new(needs: DataNeeds) -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: `query` is valid writable memory; a null data source means a
        // live query, and the query is closed in `Drop`.
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status != STATUS_OK || query.is_invalid() {
            return None;
        }

        let mut sampler = Self {
            query,
            disk_active: add_counter(query, DISK_ACTIVE_PATH),
            disk_read: add_counter(query, DISK_READ_PATH),
            disk_write: add_counter(query, DISK_WRITE_PATH),
            net_bandwidth: add_counter(query, NET_BANDWIDTH_PATH),
            net_total: add_counter(query, NET_BYTES_PATH),
            net_send: add_counter(query, NET_SEND_PATH),
            net_receive: add_counter(query, NET_RECEIVE_PATH),
            gpu: None,
            gpu_dedicated: None,
            gpu_shared: None,
            cpu_core: add_counter(query, CPU_CORE_PATH),
            cpu_frequency: add_counter(query, CPU_FREQUENCY_PATH),
            cpu_performance: add_counter(query, CPU_PERFORMANCE_PATH),
            mem_cache: add_counter(query, MEM_CACHE_PATH),
            mem_modified: add_counter(query, MEM_MODIFIED_PATH),
            mem_standby_normal: add_counter(query, MEM_STANDBY_NORMAL_PATH),
            mem_standby_reserve: add_counter(query, MEM_STANDBY_RESERVE_PATH),
            mem_standby_core: add_counter(query, MEM_STANDBY_CORE_PATH),
            process_private_ws: None,
            process_id: None,
            energy_power: None,
            needs: DataNeeds::NONE,
            gpu_collections: 0,
            private_ram_collections: 0,
            power_collections: 0,
        };
        sampler.set_needs(needs);

        // SAFETY: `query` is a live PDH query handle.
        let _ = unsafe { PdhCollectQueryData(query) };
        sampler.count_collection();

        Some(sampler)
    }

    /// Add or remove the optional counters. Windows only does the work for
    /// counters that are part of the query.
    pub fn set_needs(&mut self, needs: DataNeeds) {
        let changed = |need: DataNeeds| needs.contains(need) != self.needs.contains(need);
        let (gpu_changed, private_ram_changed, power_changed) = (
            changed(DataNeeds::GPU),
            changed(DataNeeds::PRIVATE_RAM),
            changed(DataNeeds::POWER),
        );
        if gpu_changed {
            let wanted = needs.contains(DataNeeds::GPU);
            for (counter, path) in [
                (&mut self.gpu, GPU_ENGINE_PATH),
                (&mut self.gpu_dedicated, GPU_DEDICATED_PATH),
                (&mut self.gpu_shared, GPU_SHARED_PATH),
            ] {
                switch_counter(self.query, counter, path, wanted);
            }
            self.gpu_collections = 0;
        }
        if private_ram_changed {
            let wanted = needs.contains(DataNeeds::PRIVATE_RAM);
            for (counter, path) in [
                (&mut self.process_private_ws, PROCESS_PRIVATE_WS_PATH),
                (&mut self.process_id, PROCESS_ID_PATH),
            ] {
                switch_counter(self.query, counter, path, wanted);
            }
            self.private_ram_collections = 0;
        }
        if power_changed {
            let wanted = needs.contains(DataNeeds::POWER);
            switch_counter(
                self.query,
                &mut self.energy_power,
                ENERGY_POWER_PATH,
                wanted,
            );
            self.power_collections = 0;
        }
        self.needs = needs;
    }

    fn count_collection(&mut self) {
        self.gpu_collections = self.gpu_collections.saturating_add(1);
        self.private_ram_collections = self.private_ram_collections.saturating_add(1);
        self.power_collections = self.power_collections.saturating_add(1);
    }

    /// Optional data the last sample has real values for. GPU use and energy
    /// meter power are rates and need two collections.
    pub fn ready(&self) -> DataNeeds {
        let mut ready = DataNeeds::NONE;
        if self.needs.contains(DataNeeds::GPU) && self.gpu_collections >= 2 {
            ready = ready.union(DataNeeds::GPU);
        }
        if self.needs.contains(DataNeeds::PRIVATE_RAM) && self.private_ram_collections >= 1 {
            ready = ready.union(DataNeeds::PRIVATE_RAM);
        }
        if self.needs.contains(DataNeeds::POWER) && self.power_collections >= 2 {
            ready = ready.union(DataNeeds::POWER);
        }
        ready
    }

    pub fn sample(&mut self) -> PdhSample {
        // SAFETY: `query` is a live PDH query handle.
        if unsafe { PdhCollectQueryData(self.query) } != STATUS_OK {
            return PdhSample::default();
        }
        self.count_collection();

        let disk_instances = disk_instances(self.disk_active, self.disk_read, self.disk_write);
        let disk_busy_percent = disk_instances
            .values()
            .filter_map(|disk| disk.active_percent)
            .fold(None::<f32>, |current, value| {
                Some(current.map_or(value, |old| old.max(value)))
            });

        let network_instances = network_instances(
            self.net_bandwidth,
            self.net_total,
            self.net_send,
            self.net_receive,
        );
        let network_percent = network_instances
            .values()
            .filter_map(network_utilization_percent)
            .fold(None::<f32>, |current, value| {
                Some(current.map_or(value, |old| old.max(value)))
            });

        let (gpu_percent, gpu_percent_by_pid, gpu_engine_by_pid, mut gpu_instances) = match self.gpu
        {
            Some(counter) => gpu_utilization(counter),
            None => (None, HashMap::new(), HashMap::new(), HashMap::new()),
        };
        gpu_memory(self.gpu_dedicated, self.gpu_shared, &mut gpu_instances);
        let gpu_percent = gpu_instances
            .values()
            .filter_map(|adapter| adapter.utilization_percent)
            .fold(gpu_percent, |current, value| {
                Some(current.map_or(value, |old| old.max(value)))
            });

        let per_core_percent = cpu_per_core(self.cpu_core);
        let cpu_frequency_mhz = self
            .cpu_frequency
            .and_then(read_scalar)
            .filter(|value| *value > 0.0)
            .map(|value| value.round() as u32);
        let cpu_performance_percent = self
            .cpu_performance
            .and_then(read_scalar)
            .map(|value| value.clamp(0.0, 1000.0) as f32);

        let private_working_set_by_pid =
            process_private_working_set(self.process_private_ws, self.process_id);
        let power_watts = self
            .energy_power
            .and_then(|counter| aggregate_energy_power_watts(read_array(counter)));

        let memory_cached_bytes = self.mem_cache.and_then(read_scalar).map(bytes_from_f64);
        let memory_modified_bytes = self.mem_modified.and_then(read_scalar).map(bytes_from_f64);
        let standby_parts = [
            self.mem_standby_normal,
            self.mem_standby_reserve,
            self.mem_standby_core,
        ]
        .into_iter()
        .filter_map(|counter| counter.and_then(read_scalar))
        .collect::<Vec<_>>();
        let memory_standby_bytes = if standby_parts.is_empty() {
            None
        } else {
            Some(bytes_from_f64(standby_parts.iter().sum()))
        };

        PdhSample {
            disk_busy_percent,
            network_percent,
            gpu_percent,
            gpu_percent_by_pid,
            gpu_engine_by_pid,
            power_watts,
            private_working_set_by_pid,
            disk_instances,
            network_instances,
            gpu_instances,
            per_core_percent,
            cpu_frequency_mhz,
            cpu_performance_percent,
            memory_cached_bytes,
            memory_modified_bytes,
            memory_standby_bytes,
        }
    }
}

impl Drop for PdhSampler {
    fn drop(&mut self) {
        // SAFETY: `self.query` was opened by `PdhOpenQueryW` in `new`.
        let _ = unsafe { PdhCloseQuery(self.query) };
    }
}

fn bytes_from_f64(value: f64) -> u64 {
    if value.is_finite() && value > 0.0 {
        value as u64
    } else {
        0
    }
}

fn add_counter(query: PDH_HQUERY, path: &str) -> Option<PDH_HCOUNTER> {
    let wide = wide_string(path);
    let mut counter = PDH_HCOUNTER::default();
    // SAFETY: `query` is live and `wide` is a nul-terminated UTF-16 path.
    let status = unsafe { PdhAddEnglishCounterW(query, PCWSTR(wide.as_ptr()), 0, &mut counter) };
    (status == STATUS_OK && !counter.is_invalid()).then_some(counter)
}

fn switch_counter(query: PDH_HQUERY, counter: &mut Option<PDH_HCOUNTER>, path: &str, wanted: bool) {
    if wanted {
        *counter = add_counter(query, path);
    } else if let Some(old) = counter.take() {
        // SAFETY: `old` was added to this live query and is not used again.
        let _ = unsafe { PdhRemoveCounter(old) };
    }
}

fn read_scalar(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut value = PDH_FMT_COUNTERVALUE::default();
    // SAFETY: `counter` belongs to a live query and `value` is writable.
    let status = unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value) };
    if status != STATUS_OK || value.CStatus != STATUS_OK {
        return None;
    }
    // SAFETY: `PDH_FMT_DOUBLE` was requested, so the double union field is active.
    let value = unsafe { value.Anonymous.doubleValue };
    value.is_finite().then_some(value)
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
    let capacity = (buffer_size as usize).div_ceil(item_size).max(1);
    let mut buffer = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); capacity];
    let mut actual_size = buffer_size;
    let mut actual_count = item_count;
    // SAFETY: The buffer holds at least `actual_size` bytes and PDH writes at
    // most `actual_count` items into it.
    let status = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut actual_size,
            &mut actual_count,
            Some(buffer.as_mut_ptr()),
        )
    };
    if status != PDH_MORE_DATA && status != STATUS_OK {
        return Vec::new();
    }

    let mut values = Vec::with_capacity(actual_count as usize);
    for item in buffer.iter().take(actual_count as usize) {
        // SAFETY: `PDH_FMT_DOUBLE` was requested, so the double union field is active.
        let value = unsafe { item.FmtValue.Anonymous.doubleValue };
        if !value.is_finite() {
            continue;
        }
        // SAFETY: PDH returns a valid nul-terminated UTF-16 instance name that
        // stays valid for the lifetime of `buffer`.
        let name = unsafe { pwstr_to_string(item.szName) };
        if !name.is_empty() {
            values.push((name, value));
        }
    }
    values
}

fn array_map(counter: Option<PDH_HCOUNTER>) -> HashMap<String, f64> {
    counter
        .map(read_array)
        .unwrap_or_default()
        .into_iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value))
        .collect()
}

fn disk_instances(
    active_counter: Option<PDH_HCOUNTER>,
    read_counter: Option<PDH_HCOUNTER>,
    write_counter: Option<PDH_HCOUNTER>,
) -> HashMap<u32, DiskPdh> {
    let mut names: HashMap<u32, String> = HashMap::new();
    let active = active_counter.map(read_array).unwrap_or_default();
    for (name, _) in &active {
        if let Some((index, _)) = parse_disk_instance(name)
            && !name.eq_ignore_ascii_case("_total")
        {
            names.entry(index).or_insert_with(|| name.clone());
        }
    }
    let read = array_map(read_counter);
    let write = array_map(write_counter);
    let mut result: HashMap<u32, DiskPdh> = HashMap::new();
    for (name, value) in active {
        let Some((index, letters)) = parse_disk_instance(&name) else {
            continue;
        };
        if name.eq_ignore_ascii_case("_total") {
            continue;
        }
        let key = name.to_ascii_lowercase();
        let entry = result.entry(index).or_default();
        entry.active_percent = Some(value.clamp(0.0, 100.0) as f32);
        if entry.letters.is_empty() {
            entry.letters = letters;
        }
        entry.read_bps = read.get(&key).copied().filter(|value| *value >= 0.0);
        entry.write_bps = write.get(&key).copied().filter(|value| *value >= 0.0);
    }
    for (index, name) in names {
        if let std::collections::hash_map::Entry::Vacant(entry) = result.entry(index) {
            let key = name.to_ascii_lowercase();
            let letters = parse_disk_instance(&name)
                .map(|(_, l)| l)
                .unwrap_or_default();
            entry.insert(DiskPdh {
                active_percent: None,
                read_bps: read.get(&key).copied(),
                write_bps: write.get(&key).copied(),
                letters,
            });
        }
    }
    result
}

/// Parse a PhysicalDisk instance name like `0 D:` or `1 C: D:`.
fn parse_disk_instance(name: &str) -> Option<(u32, Vec<String>)> {
    let mut parts = name.split_whitespace();
    let index = parts.next()?.parse::<u32>().ok()?;
    let letters = parts
        .filter(|part| part.len() == 2 && part.ends_with(':'))
        .map(|part| part.to_ascii_uppercase())
        .collect();
    Some((index, letters))
}

fn network_instances(
    bandwidth_counter: Option<PDH_HCOUNTER>,
    total_counter: Option<PDH_HCOUNTER>,
    send_counter: Option<PDH_HCOUNTER>,
    receive_counter: Option<PDH_HCOUNTER>,
) -> HashMap<String, NetworkPdh> {
    let bandwidth = array_map(bandwidth_counter);
    let total = array_map(total_counter);
    let send = array_map(send_counter);
    let receive = array_map(receive_counter);
    let mut result: HashMap<String, NetworkPdh> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    names.extend(bandwidth.keys().cloned());
    names.extend(total.keys().cloned());
    names.extend(send.keys().cloned());
    names.extend(receive.keys().cloned());
    names.sort();
    names.dedup();
    for name in names {
        result.insert(
            name.clone(),
            NetworkPdh {
                bandwidth_bps: bandwidth.get(&name).copied().filter(|value| *value > 0.0),
                total_bps: total.get(&name).copied().filter(|value| *value >= 0.0),
                send_bps: send.get(&name).copied().filter(|value| *value >= 0.0),
                receive_bps: receive.get(&name).copied().filter(|value| *value >= 0.0),
            },
        );
    }
    result
}

fn network_utilization_percent(network: &NetworkPdh) -> Option<f32> {
    let bandwidth = network.bandwidth_bps?;
    let bytes = network.total_bps?;
    if bandwidth <= 0.0 || bytes < 0.0 {
        return None;
    }
    Some(((bytes * 8.0 / bandwidth) * 100.0).clamp(0.0, 100.0) as f32)
}

/// Minimum utilization (%) for an engine to count as active, matching the
/// 0.1% display threshold so idle processes stay blank in the GPU engine column.
const MIN_ACTIVE_GPU_PERCENT: f32 = 0.05;

type GpuUtilization = (
    Option<f32>,
    HashMap<u32, f32>,
    HashMap<u32, ProcessGpuEngine>,
    HashMap<String, GpuAdapterPdh>,
);

fn gpu_utilization(counter: PDH_HCOUNTER) -> GpuUtilization {
    aggregate_gpu_samples(read_array(counter))
}

fn aggregate_gpu_samples(samples: impl IntoIterator<Item = (String, f64)>) -> GpuUtilization {
    let mut by_pid: HashMap<u32, f32> = HashMap::new();
    let mut by_pid_engine: HashMap<(u32, String, u32, String), f32> = HashMap::new();
    let mut by_adapter_engine: HashMap<(String, String), f32> = HashMap::new();

    for (instance, value) in samples {
        let Some(parsed) = parse_gpu_instance(&instance) else {
            continue;
        };
        let value = value.max(0.0) as f32;
        *by_pid.entry(parsed.pid).or_default() += value;
        if let Some(engine_type) = parsed.engine_type {
            *by_pid_engine
                .entry((
                    parsed.pid,
                    parsed.luid_key.clone(),
                    parsed.phys,
                    engine_type,
                ))
                .or_default() += value;
        }
        *by_adapter_engine
            .entry((parsed.luid_key, parsed.engine_key))
            .or_default() += value;
    }

    for value in by_pid.values_mut() {
        *value = value.clamp(0.0, 100.0);
    }

    let mut busiest_by_pid: HashMap<u32, (f32, ProcessGpuEngine)> = HashMap::new();
    for ((pid, luid_key, phys, engine_type), value) in by_pid_engine {
        if value < MIN_ACTIVE_GPU_PERCENT {
            continue;
        }
        let candidate = ProcessGpuEngine {
            luid_key,
            phys,
            engine_type,
        };
        let replace = match busiest_by_pid.get(&pid) {
            None => true,
            Some((best, current)) => {
                value > *best
                    || ((value - *best).abs() < f32::EPSILON
                        && (&candidate.luid_key, &candidate.engine_type)
                            < (&current.luid_key, &current.engine_type))
            }
        };
        if replace {
            busiest_by_pid.insert(pid, (value, candidate));
        }
    }
    let gpu_engine_by_pid = busiest_by_pid
        .into_iter()
        .map(|(pid, (_, engine))| (pid, engine))
        .collect();

    let mut gpu_instances: HashMap<String, GpuAdapterPdh> = HashMap::new();
    for ((luid_key, _engine), value) in by_adapter_engine {
        let entry = gpu_instances.entry(luid_key).or_default();
        let value = value.clamp(0.0, 100.0);
        entry.utilization_percent = Some(
            entry
                .utilization_percent
                .map_or(value, |current| current.max(value)),
        );
    }

    let overall = gpu_instances
        .values()
        .filter_map(|adapter| adapter.utilization_percent)
        .fold(0.0_f32, f32::max);
    (Some(overall), by_pid, gpu_engine_by_pid, gpu_instances)
}

fn gpu_memory(
    dedicated_counter: Option<PDH_HCOUNTER>,
    shared_counter: Option<PDH_HCOUNTER>,
    adapters: &mut HashMap<String, GpuAdapterPdh>,
) {
    for (counter, dedicated) in [(dedicated_counter, true), (shared_counter, false)] {
        let Some(counter) = counter else { continue };
        let mut totals: HashMap<String, u64> = HashMap::new();
        for (instance, value) in read_array(counter) {
            let Some(luid_key) = parse_gpu_memory_instance(&instance) else {
                continue;
            };
            if value > 0.0 {
                *totals.entry(luid_key).or_default() += value as u64;
            }
        }
        for (key, total) in totals {
            let entry = adapters.entry(key).or_default();
            if dedicated {
                entry.dedicated_used_bytes = Some(total);
            } else {
                entry.shared_used_bytes = Some(total);
            }
        }
    }
}

fn cpu_per_core(counter: Option<PDH_HCOUNTER>) -> Vec<f32> {
    let mut cores: Vec<(u32, f32)> = counter
        .map(read_array)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(name, value)| {
            if name.eq_ignore_ascii_case("_total") {
                return None;
            }
            name.parse::<u32>()
                .ok()
                .map(|index| (index, value.clamp(0.0, 100.0) as f32))
        })
        .collect();
    cores.sort_by_key(|(index, _)| *index);
    cores.into_iter().map(|(_, value)| value).collect()
}

struct ParsedGpuInstance {
    pid: u32,
    luid_key: String,
    phys: u32,
    engine_key: String,
    engine_type: Option<String>,
}

/// Parse `pid_1234_luid_0x00000000_0x0000f0f0_phys_0_eng_7_engtype_3d`.
fn parse_gpu_instance(instance: &str) -> Option<ParsedGpuInstance> {
    let rest = instance.strip_prefix("pid_")?;
    let (pid, remainder) = rest.split_once('_')?;
    let pid = pid.parse::<u32>().ok()?;
    let luid_key = parse_luid_key(remainder)?;
    let lower = remainder.to_ascii_lowercase();
    let phys = lower
        .split("_phys_")
        .nth(1)
        .and_then(|after| after.split('_').next())
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);
    let engine_type = lower
        .find("_engtype_")
        .map(|index| &remainder[index + "_engtype_".len()..])
        .map(format_gpu_engine_type)
        .filter(|name| !name.is_empty());
    Some(ParsedGpuInstance {
        pid,
        luid_key,
        phys,
        engine_key: lower,
        engine_type,
    })
}

/// Format a raw PDH `engtype_` suffix (such as `3d` or `VideoDecode`) to match
/// Windows Task Manager labels.
pub(crate) fn format_gpu_engine_type(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_')
        .collect::<String>()
        .to_ascii_lowercase();
    match compact.as_str() {
        "3d" => return "3D".to_string(),
        "copy" => return "Copy".to_string(),
        "videodecode" => return "Video Decode".to_string(),
        "videoencode" => return "Video Encode".to_string(),
        "videoprocessing" => return "Video Processing".to_string(),
        "sceneassembly" => return "Scene Assembly".to_string(),
        "legacyoverlay" => return "Legacy Overlay".to_string(),
        "highpriority3d" => return "High Priority 3D".to_string(),
        "highprioritycompute" => return "High Priority Compute".to_string(),
        "security" => return "Security".to_string(),
        "vr" => return "VR".to_string(),
        "gdirender" => return "GDI Render".to_string(),
        "cuda" => return "CUDA".to_string(),
        "rtcore" => return "RT Core".to_string(),
        _ => {}
    }

    let chars: Vec<char> = trimmed.chars().collect();
    let mut out = String::with_capacity(trimmed.len() + 4);
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c.is_whitespace() {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            continue;
        }
        if i > 0 {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
            let camel_break = (prev.is_ascii_lowercase() && c.is_ascii_uppercase())
                || (prev.is_ascii_uppercase() && c.is_ascii_uppercase() && next_lower);
            if camel_break && !out.ends_with(' ') {
                out.push(' ');
            }
        }
        if out.is_empty() || out.ends_with(' ') {
            out.push(c.to_ascii_uppercase());
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn parse_gpu_memory_instance(instance: &str) -> Option<String> {
    parse_luid_key(instance)
}

/// Parse the LUID portion of a GPU counter instance. The two 32-bit halves are
/// normalized so instance formatting differences cannot break adapter mapping.
fn parse_luid_key(instance: &str) -> Option<String> {
    let mut parts = instance.split('_');
    let first = parts.next()?;
    if !first.eq_ignore_ascii_case("luid") {
        return None;
    }
    let high = parse_hex_u32(parts.next()?)?;
    let low = parse_hex_u32(parts.next()?)?;
    Some(luid_key(high, low))
}

fn parse_hex_u32(value: &str) -> Option<u32> {
    let value = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value);
    u32::from_str_radix(value, 16).ok()
}

pub fn luid_key(a: u32, b: u32) -> String {
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    format!("{low:08x}_{high:08x}")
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

    let mut result = HashMap::new();
    for (name, value) in read_array(private_ws_counter) {
        let Some(pid) = pids_by_instance.get(&name.to_ascii_lowercase()).copied() else {
            continue;
        };
        if value >= 0.0 {
            result.insert(pid, value.round() as u64);
        }
    }
    result
}

/// Convert `\Energy Meter(*)\Power` samples (in milliwatts) to total CPU
/// package watts. Prefers `*_pkg` package domains so per-core sub-domains are
/// not double-counted, falling back to `*_core`/`*_pp0`, `_total`, or all
/// non-total positive instances when package domains are absent.
fn aggregate_energy_power_watts(samples: impl IntoIterator<Item = (String, f64)>) -> Option<f32> {
    let mut pkg_mw = 0.0_f64;
    let mut has_pkg = false;
    let mut core_mw = 0.0_f64;
    let mut has_core = false;
    let mut total_mw = None;
    let mut other_mw = 0.0_f64;
    let mut has_other = false;

    for (name, value) in samples {
        if !value.is_finite() || value <= 0.0 {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower == "_total" {
            total_mw = Some(value);
        } else if lower.ends_with("_pkg") || lower.contains("_pkg_") {
            pkg_mw += value;
            has_pkg = true;
        } else if lower.ends_with("_core") || lower.ends_with("_pp0") {
            core_mw += value;
            has_core = true;
        } else {
            other_mw += value;
            has_other = true;
        }
    }

    let milliwatts = if has_pkg {
        Some(pkg_mw)
    } else if has_core {
        Some(core_mw)
    } else if let Some(total) = total_mw {
        Some(total)
    } else if has_other {
        Some(other_mw)
    } else {
        None
    };

    milliwatts.map(|mw| (mw / 1000.0) as f32)
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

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
        let parsed = parse_gpu_instance(
            "pid_13232_luid_0x00000000_0x0000f0f0_phys_1_eng_7_engtype_videoencode",
        )
        .expect("instance should parse");
        assert_eq!(parsed.pid, 13232);
        assert_eq!(parsed.luid_key, luid_key(0, 0x0000f0f0));
        assert_eq!(parsed.phys, 1);
        assert_eq!(parsed.engine_type.as_deref(), Some("Video Encode"));
        assert_eq!(
            parsed.engine_key,
            "luid_0x00000000_0x0000f0f0_phys_1_eng_7_engtype_videoencode"
        );
        assert_eq!(format_gpu_engine_type("3d"), "3D");
        assert_eq!(format_gpu_engine_type("VideoDecode"), "Video Decode");
        assert_eq!(format_gpu_engine_type("Compute_0"), "Compute 0");
        assert_eq!(format_gpu_engine_type("Graphics_1"), "Graphics 1");
        assert!(parse_gpu_instance("not_a_gpu_instance").is_none());
        assert!(parse_gpu_instance("pid_notanumber_luid_0").is_none());
    }

    #[test]
    fn picks_busiest_gpu_engine_and_leaves_idle_processes_blank() {
        let samples = vec![
            (
                "pid_100_luid_0x00000000_0x0000f0f0_phys_0_eng_0_engtype_3D".to_string(),
                12.5,
            ),
            (
                "pid_100_luid_0x00000000_0x0000f0f0_phys_0_eng_1_engtype_Copy".to_string(),
                2.0,
            ),
            // Two Copy engines combined beat 3D for PID 200.
            (
                "pid_200_luid_0x00000000_0x0000f0f0_phys_0_eng_0_engtype_3D".to_string(),
                4.0,
            ),
            (
                "pid_200_luid_0x00000000_0x0000f0f0_phys_0_eng_1_engtype_Copy".to_string(),
                3.0,
            ),
            (
                "pid_200_luid_0x00000000_0x0000f0f0_phys_0_eng_2_engtype_Copy".to_string(),
                3.0,
            ),
            // Idle process stays blank.
            (
                "pid_300_luid_0x00000000_0x0000f0f0_phys_0_eng_0_engtype_3D".to_string(),
                0.0,
            ),
        ];
        let (_overall, _by_pid, engines, _adapters) = aggregate_gpu_samples(samples);
        assert_eq!(engines.get(&100).unwrap().engine_type, "3D");
        assert_eq!(engines.get(&200).unwrap().engine_type, "Copy");
        assert!(!engines.contains_key(&300));
    }

    #[test]
    fn parses_disk_instance_names() {
        let (index, letters) = parse_disk_instance("0 D:").expect("disk instance");
        assert_eq!(index, 0);
        assert_eq!(letters, vec!["D:".to_string()]);
        let (index, letters) = parse_disk_instance("1 C: E:").expect("disk instance");
        assert_eq!(index, 1);
        assert_eq!(letters, vec!["C:".to_string(), "E:".to_string()]);
        assert!(parse_disk_instance("_Total").is_none());
    }

    #[test]
    fn aggregates_energy_meter_package_watts_without_double_counting_cores() {
        let samples = vec![
            ("rapl_package0_core0_core".to_string(), 5_000.0),
            ("rapl_package0_core1_core".to_string(), 4_500.0),
            ("rapl_package0_pkg".to_string(), 28_500.0),
            ("_total".to_string(), 0.0),
        ];
        let watts = aggregate_energy_power_watts(samples).expect("package power");
        assert!((watts - 28.5).abs() < 1e-4);

        // Multi-socket systems sum both packages.
        let dual = vec![
            ("rapl_package0_pkg".to_string(), 30_000.0),
            ("rapl_package1_pkg".to_string(), 25_000.0),
        ];
        assert!((aggregate_energy_power_watts(dual).unwrap() - 55.0).abs() < 1e-4);

        // Fallback to _total when only _total is positive.
        assert_eq!(
            aggregate_energy_power_watts(vec![("_total".to_string(), 12_000.0)]),
            Some(12.0)
        );
        // All zero or empty => None.
        assert_eq!(
            aggregate_energy_power_watts(vec![("_total".to_string(), 0.0)]),
            None
        );
    }

    #[test]
    fn pdh_sampler_can_be_constructed_and_sampled() {
        let Some(mut sampler) = PdhSampler::new(DataNeeds::ALL) else {
            return;
        };
        let _ = sampler.sample();
        let second = sampler.sample();
        if let Some(disk) = second.disk_busy_percent {
            assert!((0.0..=100.0).contains(&disk));
        }
        if let Some(gpu) = second.gpu_percent {
            assert!((0.0..=100.0).contains(&gpu));
        }
    }
}
