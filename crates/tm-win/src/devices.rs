//! Static device enumeration cached and merged with PDH counter samples.

use std::collections::{BTreeSet, HashMap};
use std::ffi::c_void;
use std::mem::size_of;
use std::time::{Duration, Instant};

use tm_core::{
    CpuDeviceSnapshot, DevicesSnapshot, DiskDeviceSnapshot, GpuDeviceSnapshot,
    NetworkDeviceSnapshot,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GAA_FLAG_SKIP_UNICAST, GET_ADAPTERS_ADDRESSES_FLAGS, GetAdaptersAddresses, GetIfTable2,
    IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::{
    BusTypeAta, BusTypeNvme, BusTypeSas, BusTypeSata, BusTypeScsi, BusTypeUsb, BusTypeVirtual,
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_MODE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetDiskFreeSpaceExW, OPEN_EXISTING, STORAGE_BUS_TYPE,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, GET_LENGTH_INFORMATION, IOCTL_DISK_GET_LENGTH_INFO,
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY,
    StorageDeviceProperty, StorageDeviceSeekPenaltyProperty,
};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformation, GetSystemInfo, GetTickCount64, RelationProcessorCore,
    RelationProcessorPackage, SYSTEM_INFO, SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
};
use windows::Win32::System::Threading::{IsProcessorFeaturePresent, PF_VIRT_FIRMWARE_ENABLED};
use windows::core::{PCSTR, PCWSTR, PSTR, PWSTR};

use crate::pdh::{NetworkPdh, PdhSample, luid_key};

const ERROR_BUFFER_OVERFLOW: u32 = 111;
const MAX_DISK_PROBES: u32 = 16;
const CATALOG_REFRESH: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default)]
struct DiskMeta {
    index: u32,
    model: String,
    bus_type: String,
    media_type: String,
    capacity_bytes: Option<u64>,
}

#[derive(Debug, Clone, Default)]
struct NetworkMeta {
    key: String,
    luid: u64,
    title: String,
    name: String,
    description: String,
    status: String,
    is_up: bool,
    is_extra: bool,
    link_speed_bps: Option<u64>,
}

#[derive(Debug, Clone, Default)]
struct GpuMeta {
    key: String,
    index: u32,
    name: String,
    dedicated_limit_bytes: Option<u64>,
    shared_limit_bytes: Option<u64>,
    driver_version: Option<String>,
}

/// Cached device metadata. Counters are sampled every second in `PdhSampler`.
pub struct DeviceCatalog {
    cpu_name: String,
    cpu_base_speed_mhz: u32,
    cpu_sockets: u32,
    cpu_cores: u32,
    cpu_logical_processors: u32,
    cpu_virtualization_enabled: Option<bool>,
    disks: Vec<DiskMeta>,
    networks: Vec<NetworkMeta>,
    gpus: Vec<GpuMeta>,
    previous_network: HashMap<u64, (u64, u64, Instant)>,
    last_refresh: Instant,
}

impl DeviceCatalog {
    pub fn new() -> Self {
        let mut catalog = Self {
            cpu_name: String::new(),
            cpu_base_speed_mhz: 0,
            cpu_sockets: 0,
            cpu_cores: 0,
            cpu_logical_processors: 0,
            cpu_virtualization_enabled: None,
            disks: Vec::new(),
            networks: Vec::new(),
            gpus: Vec::new(),
            previous_network: HashMap::new(),
            last_refresh: Instant::now() - CATALOG_REFRESH,
        };
        catalog.refresh_if_needed();
        catalog
    }

    pub fn refresh_if_needed(&mut self) {
        if self.last_refresh.elapsed() < CATALOG_REFRESH {
            return;
        }
        self.refresh();
    }

    /// Display index (`GPU 0`, `GPU 1`, ...) for a normalized adapter LUID key.
    pub fn gpu_index(&self, luid_key: &str) -> Option<u32> {
        self.gpus
            .iter()
            .find(|gpu| gpu.key == luid_key)
            .map(|gpu| gpu.index)
    }

    fn refresh(&mut self) {
        let cpu_key = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
        self.cpu_name = registry_string(cpu_key, "ProcessorNameString")
            .unwrap_or_else(|| "Unknown processor".to_string());
        self.cpu_base_speed_mhz = registry_u32(cpu_key, "~MHz").unwrap_or(0);
        let (sockets, cores, logical) = processor_topology();
        self.cpu_sockets = sockets;
        self.cpu_cores = cores;
        self.cpu_logical_processors = logical;
        // SAFETY: IsProcessorFeaturePresent takes a documented feature id.
        self.cpu_virtualization_enabled =
            Some(unsafe { IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED) }.as_bool());

        self.disks = enumerate_disks();
        self.networks = enumerate_networks();
        self.gpus = enumerate_gpus();
        self.last_refresh = Instant::now();
    }

    pub fn snapshot(&mut self, pdh: &PdhSample) -> DevicesSnapshot {
        let mut disk_indexes: BTreeSet<u32> = self.disks.iter().map(|disk| disk.index).collect();
        disk_indexes.extend(pdh.disk_instances.keys().copied());
        let mut disks = Vec::new();
        for index in disk_indexes {
            let meta = self.disks.iter().find(|disk| disk.index == index);
            let counters = pdh.disk_instances.get(&index);
            let mut letters = counters.map(|c| c.letters.clone()).unwrap_or_default();
            letters.sort();
            letters.dedup();
            if meta.is_none() && letters.is_empty() {
                continue;
            }
            let volume = letters.first().and_then(|letter| volume_space(letter));
            let capacity_bytes = meta
                .and_then(|m| m.capacity_bytes)
                .or_else(|| volume.map(|(total, _)| total));
            let free_bytes = volume.map(|(_, free)| free);
            disks.push(DiskDeviceSnapshot {
                key: format!("disk-{index}"),
                index,
                model: meta.map(|m| m.model.clone()).unwrap_or_default(),
                bus_type: meta.map(|m| m.bus_type.clone()).unwrap_or_default(),
                media_type: meta.map(|m| m.media_type.clone()).unwrap_or_default(),
                drive_letters: letters,
                capacity_bytes,
                free_bytes,
                active_percent: counters.and_then(|c| c.active_percent),
                read_bytes_per_sec: counters.and_then(|c| c.read_bps),
                write_bytes_per_sec: counters.and_then(|c| c.write_bps),
            });
        }

        let interface_rates = self.sample_interface_rates();
        let mut networks = Vec::new();
        for meta in &self.networks {
            let counters = find_network_counters(pdh, meta);
            let interface = interface_rates.get(&meta.luid).copied();
            let send = interface
                .and_then(|(send, _)| send)
                .or_else(|| counters.and_then(|c| c.send_bps));
            let receive = interface
                .and_then(|(_, receive)| receive)
                .or_else(|| counters.and_then(|c| c.receive_bps));
            let total = match (send, receive) {
                (None, None) => counters.and_then(|c| c.total_bps),
                (send, receive) => Some(send.unwrap_or(0.0) + receive.unwrap_or(0.0)),
            };
            let bandwidth = meta.link_speed_bps.map(|speed| speed as f64).or_else(|| {
                counters
                    .and_then(|c| c.bandwidth_bps)
                    .filter(|value| *value > 0.0)
            });
            let utilization_percent = match (total, bandwidth) {
                (Some(total), Some(bandwidth)) if bandwidth > 0.0 => {
                    Some(((total * 8.0 / bandwidth) * 100.0).clamp(0.0, 100.0) as f32)
                }
                _ => None,
            };
            networks.push(NetworkDeviceSnapshot {
                key: meta.key.clone(),
                title: meta.title.clone(),
                name: meta.name.clone(),
                description: meta.description.clone(),
                status: meta.status.clone(),
                is_up: meta.is_up,
                is_extra: meta.is_extra,
                link_speed_bps: meta
                    .link_speed_bps
                    .or_else(|| bandwidth.map(|value| value.round() as u64)),
                utilization_percent,
                send_bytes_per_sec: send,
                receive_bytes_per_sec: receive,
            });
        }

        let gpus = self
            .gpus
            .iter()
            .map(|meta| {
                let counters = pdh.gpu_instances.get(&meta.key);
                GpuDeviceSnapshot {
                    key: meta.key.clone(),
                    index: meta.index,
                    name: meta.name.clone(),
                    utilization_percent: counters.and_then(|c| c.utilization_percent),
                    dedicated_memory_used_bytes: counters.and_then(|c| c.dedicated_used_bytes),
                    dedicated_memory_limit_bytes: meta.dedicated_limit_bytes,
                    shared_memory_used_bytes: counters.and_then(|c| c.shared_used_bytes),
                    shared_memory_limit_bytes: meta.shared_limit_bytes,
                    driver_version: meta.driver_version.clone(),
                }
            })
            .collect();

        let current_speed_mhz = pdh.cpu_frequency_mhz.or_else(|| {
            pdh.cpu_performance_percent
                .map(|percent| ((self.cpu_base_speed_mhz as f32) * percent / 100.0).round() as u32)
        });
        let mut per_core_percent = pdh.per_core_percent.clone();
        if per_core_percent.is_empty() && self.cpu_logical_processors > 0 {
            per_core_percent = vec![0.0; self.cpu_logical_processors as usize];
        }

        DevicesSnapshot {
            cpu: CpuDeviceSnapshot {
                name: self.cpu_name.clone(),
                base_speed_mhz: self.cpu_base_speed_mhz,
                current_speed_mhz,
                sockets: self.cpu_sockets,
                cores: self.cpu_cores,
                logical_processors: self.cpu_logical_processors,
                virtualization_enabled: self.cpu_virtualization_enabled,
                uptime_seconds: unsafe { GetTickCount64() / 1000 },
                per_core_percent,
            },
            disks,
            networks,
            gpus,
            memory_cached_bytes: pdh.memory_cached_bytes,
            memory_modified_bytes: pdh.memory_modified_bytes,
            memory_standby_bytes: pdh.memory_standby_bytes,
        }
    }
}

impl DeviceCatalog {
    fn sample_interface_rates(&mut self) -> HashMap<u64, (Option<f64>, Option<f64>)> {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        // SAFETY: GetIfTable2 allocates the table; it is released below.
        let status = unsafe { GetIfTable2(&mut table) };
        if status.0 != 0 || table.is_null() {
            return HashMap::new();
        }
        let now = Instant::now();
        let mut rates = HashMap::new();
        // SAFETY: `table` points to a valid MIB_IF_TABLE2 with `NumEntries` rows.
        let count = unsafe { (*table).NumEntries as usize };
        for index in 0..count {
            // SAFETY: `Table` is a flexible array of `count` MIB_IF_ROW2 entries.
            let row = unsafe { (*table).Table.as_ptr().add(index).read_unaligned() };
            let luid = unsafe { row.InterfaceLuid.Value };
            let in_octets = row.InOctets;
            let out_octets = row.OutOctets;
            if let Some((previous_in, previous_out, previous_time)) =
                self.previous_network.get(&luid)
            {
                let elapsed = now.duration_since(*previous_time).as_secs_f64();
                if elapsed > 0.05 {
                    let send = out_octets.saturating_sub(*previous_out) as f64 / elapsed;
                    let receive = in_octets.saturating_sub(*previous_in) as f64 / elapsed;
                    rates.insert(luid, (Some(send), Some(receive)));
                }
            }
            self.previous_network
                .insert(luid, (in_octets, out_octets, now));
        }
        // SAFETY: Table was allocated by GetIfTable2.
        unsafe { FreeMibTable(table as *const c_void) };
        rates
    }
}

fn volume_space(letter: &str) -> Option<(u64, u64)> {
    let root = wide_string(&format!("{letter}\\"));
    let mut available = 0u64;
    let mut total = 0u64;
    let mut free = 0u64;
    // SAFETY: All out-pointers are valid writable u64 values.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(root.as_ptr()),
            Some(&mut available),
            Some(&mut total),
            Some(&mut free),
        )
    };
    (ok.is_ok() && total > 0).then_some((total, available))
}

fn find_network_counters<'a>(pdh: &'a PdhSample, meta: &NetworkMeta) -> Option<&'a NetworkPdh> {
    let description = meta.description.to_ascii_lowercase();
    let name = meta.name.to_ascii_lowercase();
    if let Some(counters) = pdh.network_instances.get(&description) {
        return Some(counters);
    }
    if let Some(counters) = pdh.network_instances.get(&name) {
        return Some(counters);
    }
    pdh.network_instances
        .iter()
        .find(|(key, _)| {
            !key.is_empty()
                && (description.starts_with(key.as_str())
                    || key.starts_with(description.as_str())
                    || name == key.as_str())
        })
        .map(|(_, counters)| counters)
}

fn probe_disk(index: u32) -> Option<DiskMeta> {
    let path = wide_string(&format!(r"\\.\PhysicalDrive{index}"));
    // SAFETY: `path` is a valid nul-terminated wide string.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            0,
            FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0),
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .ok()?;

    let mut model = String::new();
    let mut bus_label = "Disk".to_string();
    let mut is_nvme = false;
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut buffer = [0u8; 1024];
    let mut returned = 0u32;
    // SAFETY: Buffers are valid for the duration of the call.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&query as *const _ as *const c_void),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(buffer.as_mut_ptr().cast()),
            buffer.len() as u32,
            Some(&mut returned),
            None,
        )
    }
    .is_ok()
        && returned as usize >= 28;
    if ok {
        let vendor_offset =
            u32::from_le_bytes(buffer[12..16].try_into().unwrap_or([0; 4])) as usize;
        let product_offset =
            u32::from_le_bytes(buffer[16..20].try_into().unwrap_or([0; 4])) as usize;
        let bus_type = i32::from_le_bytes(buffer[28..32].try_into().unwrap_or([0; 4]));
        let vendor = c_string_from_buffer(&buffer, vendor_offset);
        let product = c_string_from_buffer(&buffer, product_offset);
        model = match (vendor.as_deref(), product.as_deref()) {
            (Some(vendor), Some(product))
                if !vendor.is_empty()
                    && !product.to_lowercase().contains(&vendor.to_lowercase()) =>
            {
                format!("{vendor} {product}")
            }
            (_, Some(product)) if !product.is_empty() => product.to_string(),
            (Some(vendor), _) => vendor.to_string(),
            _ => String::new(),
        };
        bus_label = bus_type_label(bus_type).to_string();
        is_nvme = bus_type == BusTypeNvme.0;
    }

    let mut media_type = if is_nvme { "SSD" } else { "Disk" }.to_string();
    let seek_query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut seek = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    let mut seek_returned = 0u32;
    // SAFETY: Output descriptor is valid writable memory.
    let seek_ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&seek_query as *const _ as *const c_void),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(&mut seek as *mut _ as *mut c_void),
            size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            Some(&mut seek_returned),
            None,
        )
    }
    .is_ok()
        && seek_returned > 0;
    if seek_ok {
        media_type = if seek.IncursSeekPenalty { "HDD" } else { "SSD" }.to_string();
    }

    let mut length = GET_LENGTH_INFORMATION::default();
    let mut length_returned = 0u32;
    // SAFETY: Output struct is valid writable memory.
    let capacity_bytes = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_DISK_GET_LENGTH_INFO,
            None,
            0,
            Some(&mut length as *mut _ as *mut c_void),
            size_of::<GET_LENGTH_INFORMATION>() as u32,
            Some(&mut length_returned),
            None,
        )
    }
    .ok()
    .filter(|_| length.Length > 0)
    .map(|_| length.Length as u64);

    // SAFETY: `handle` was opened above and is closed exactly once.
    let _ = unsafe { CloseHandle(handle) };

    Some(DiskMeta {
        index,
        model,
        bus_type: bus_label,
        media_type,
        capacity_bytes,
    })
}

fn bus_type_label(value: i32) -> &'static str {
    if value == BusTypeNvme.0 {
        "NVMe"
    } else if value == BusTypeSata.0 {
        "SATA"
    } else if value == BusTypeAta.0 {
        "ATA"
    } else if value == BusTypeScsi.0 {
        "SCSI"
    } else if value == BusTypeUsb.0 {
        "USB"
    } else if value == BusTypeSas.0 {
        "SAS"
    } else if value == BusTypeVirtual.0 {
        "Virtual"
    } else {
        "Disk"
    }
}

fn c_string_from_buffer(buffer: &[u8], offset: usize) -> Option<String> {
    if offset == 0 || offset >= buffer.len() {
        return None;
    }
    let slice = &buffer[offset..];
    let end = slice
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(slice.len());
    let text = String::from_utf8_lossy(&slice[..end]).trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn enumerate_disks() -> Vec<DiskMeta> {
    let mut disks: Vec<DiskMeta> = (0..MAX_DISK_PROBES).filter_map(probe_disk).collect();
    disks.sort_by_key(|disk| disk.index);
    disks
}

fn enumerate_networks() -> Vec<NetworkMeta> {
    let flags = GET_ADAPTERS_ADDRESSES_FLAGS(
        GAA_FLAG_SKIP_UNICAST.0
            | GAA_FLAG_SKIP_ANYCAST.0
            | GAA_FLAG_SKIP_MULTICAST.0
            | GAA_FLAG_SKIP_DNS_SERVER.0,
    );
    let mut size = 0u32;
    // SAFETY: First call asks for the required buffer size.
    let status = unsafe { GetAdaptersAddresses(0, flags, None, None, &mut size) };
    if status != ERROR_BUFFER_OVERFLOW || size == 0 {
        return Vec::new();
    }
    let mut storage = vec![0u64; (size as usize).div_ceil(8)];
    // SAFETY: `storage` has at least `size` bytes and is suitably aligned.
    let status = unsafe {
        GetAdaptersAddresses(
            0,
            flags,
            None,
            Some(storage.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
            &mut size,
        )
    };
    if status != 0 {
        return Vec::new();
    }

    let mut networks = Vec::new();
    let mut current = storage.as_mut_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !current.is_null() {
        // SAFETY: The linked list lives inside `storage` for this loop.
        let adapter = unsafe { &*current };
        current = adapter.Next;
        let if_type = adapter.IfType;
        if if_type == 24 {
            // Loopback.
            continue;
        }
        let description = pwstr_to_string(adapter.Description);
        let friendly = pwstr_to_string(adapter.FriendlyName);
        let adapter_name = pstr_to_string(adapter.AdapterName);
        if description.is_empty() && friendly.is_empty() {
            continue;
        }
        let lower_description = description.to_ascii_lowercase();
        let lower_name = friendly.to_ascii_lowercase();
        let combined = format!("{lower_description} {lower_name}");
        let up = adapter.OperStatus == IfOperStatusUp;
        let is_extra = !up
            || combined.contains("hyper-v")
            || combined.contains("vethernet")
            || combined.contains("tailscale")
            || combined.contains("bluetooth")
            || combined.contains("loopback")
            || combined.contains("teredo")
            || combined.contains("isatap")
            || combined.contains("kernel debug")
            || combined.contains("wi-fi direct")
            || combined.contains("wan miniport");
        let title = if if_type == IF_TYPE_IEEE80211
            || combined.contains("wi-fi")
            || combined.contains("wireless")
        {
            "Wi-Fi".to_string()
        } else if if_type == IF_TYPE_ETHERNET_CSMACD {
            "Ethernet".to_string()
        } else if !friendly.is_empty() {
            friendly.clone()
        } else {
            "Network".to_string()
        };
        let link_speed = adapter.ReceiveLinkSpeed.max(adapter.TransmitLinkSpeed);
        let link_speed_bps = (link_speed > 0 && link_speed < u64::MAX / 2).then_some(link_speed);
        // SAFETY: NET_LUID_LH is a union; Value reads the initialized LUID.
        let luid = unsafe { adapter.Luid.Value };
        let key = if !adapter_name.is_empty() {
            adapter_name
        } else if !friendly.is_empty() {
            friendly.clone()
        } else {
            description.clone()
        };
        networks.push(NetworkMeta {
            key,
            luid,
            title,
            name: if friendly.is_empty() {
                description.clone()
            } else {
                friendly
            },
            description,
            status: if up {
                "Up".to_string()
            } else {
                "Disconnected".to_string()
            },
            is_up: up,
            is_extra,
            link_speed_bps,
        });
    }
    networks.sort_by(|a, b| {
        a.is_extra
            .cmp(&b.is_extra)
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.description.cmp(&b.description))
    });
    networks
}

fn enumerate_gpus() -> Vec<GpuMeta> {
    // SAFETY: CreateDXGIFactory1 has no preconditions.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return Vec::new();
    };
    let mut gpus = Vec::new();
    let mut raw_index = 0u32;
    loop {
        // SAFETY: EnumAdapters1 returns an error when `raw_index` is past the end.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(raw_index) }) else {
            break;
        };
        raw_index += 1;
        // SAFETY: `adapter` is a valid DXGI adapter.
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if (desc.Flags as i32 & DXGI_ADAPTER_FLAG_SOFTWARE.0) != 0 {
            continue;
        }
        let end = desc
            .Description
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end])
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let key = luid_key(desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart);
        let index = gpus.len() as u32;
        gpus.push(GpuMeta {
            key,
            index,
            driver_version: lookup_gpu_driver_version(&name),
            name,
            dedicated_limit_bytes: (desc.DedicatedVideoMemory > 0)
                .then_some(desc.DedicatedVideoMemory as u64),
            shared_limit_bytes: (desc.SharedSystemMemory > 0)
                .then_some(desc.SharedSystemMemory as u64),
        });
    }
    gpus
}

fn lookup_gpu_driver_version(name: &str) -> Option<String> {
    let base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    for index in 0..32u32 {
        let key = format!(r"{base}\{index:04}");
        let Some(description) = registry_string(&key, "DriverDesc") else {
            continue;
        };
        if description.eq_ignore_ascii_case(name)
            && let Some(version) = registry_string(&key, "DriverVersion")
        {
            return Some(version);
        }
    }
    None
}

fn processor_topology() -> (u32, u32, u32) {
    let mut info = SYSTEM_INFO::default();
    // SAFETY: `info` is valid writable memory.
    unsafe { GetSystemInfo(&mut info) };
    let logical = info.dwNumberOfProcessors.max(1);
    let mut bytes = 0u32;
    // SAFETY: Null buffer asks for the required byte count.
    let first = unsafe { GetLogicalProcessorInformation(None, &mut bytes) };
    if first.is_ok() || bytes == 0 {
        return (1, logical, logical);
    }
    let words = (bytes as usize).div_ceil(size_of::<usize>()) + 2;
    let mut buffer = vec![0usize; words];
    let mut returned = bytes;
    // SAFETY: Buffer is aligned and larger than the requested byte count.
    let ok = unsafe {
        GetLogicalProcessorInformation(
            Some(buffer.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION),
            &mut returned,
        )
    }
    .is_ok();
    if !ok {
        return (1, logical, logical);
    }
    let count = returned as usize / size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
    let entries = unsafe {
        std::slice::from_raw_parts(
            buffer.as_ptr() as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
            count,
        )
    };
    let cores = entries
        .iter()
        .filter(|entry| entry.Relationship == RelationProcessorCore)
        .count() as u32;
    let packages = entries
        .iter()
        .filter(|entry| entry.Relationship == RelationProcessorPackage)
        .count() as u32;
    (packages.max(1), cores.max(1), logical)
}

fn registry_string(subkey: &str, value: &str) -> Option<String> {
    let subkey = wide_string(subkey);
    let value = wide_string(value);
    let mut size = 0u32;
    // SAFETY: First call asks for required byte size.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status.0 != 0 || size == 0 {
        return None;
    }
    let mut buffer = vec![0u16; (size as usize / 2) + 2];
    let mut actual = (buffer.len() * 2) as u32;
    // SAFETY: Buffer is valid writable memory of `actual` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut actual),
        )
    };
    if status.0 != 0 {
        return None;
    }
    let units = (actual as usize / 2).min(buffer.len());
    let end = buffer[..units]
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units);
    let text = String::from_utf16_lossy(&buffer[..end]).trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn registry_u32(subkey: &str, value: &str) -> Option<u32> {
    let subkey = wide_string(subkey);
    let value = wide_string(value);
    let mut data = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `data` is valid writable memory and `size` describes it.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        )
    };
    (status.0 == 0).then_some(data)
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pwstr_to_string(pointer: PWSTR) -> String {
    if pointer.0.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    // SAFETY: Caller passes a nul-terminated UTF-16 buffer.
    unsafe {
        while *pointer.0.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(pointer.0, len))
    }
}

fn pstr_to_string(pointer: PSTR) -> String {
    if pointer.0.is_null() {
        return String::new();
    }
    // SAFETY: Adapter names are nul-terminated ANSI strings.
    unsafe { std::ffi::CStr::from_ptr(pointer.0 as *const i8) }
        .to_string_lossy()
        .to_string()
}

// Keep unused imports referenced so feature-gated builds stay explicit.
#[allow(dead_code)]
fn _type_checks(_: PCSTR, _: HWND, _: HANDLE, _: STORAGE_BUS_TYPE) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdh::PdhSampler;
    use tm_core::DataNeeds;

    #[test]
    fn enumerates_devices() {
        let mut catalog = DeviceCatalog::new();
        let Some(mut sampler) = PdhSampler::new(DataNeeds::ALL) else {
            return;
        };
        let _ = sampler.sample();
        let pdh = sampler.sample();
        let snapshot = catalog.snapshot(&pdh);
        eprintln!("CPU: {:?}", snapshot.cpu);
        for disk in &snapshot.disks {
            eprintln!("DISK: {:?}", disk);
        }
        for network in &snapshot.networks {
            eprintln!("NET: {:?}", network);
        }
        for gpu in &snapshot.gpus {
            eprintln!("GPU: {:?}", gpu);
        }
        eprintln!(
            "MEM: cached={:?} modified={:?} standby={:?}",
            snapshot.memory_cached_bytes,
            snapshot.memory_modified_bytes,
            snapshot.memory_standby_bytes
        );
        assert!(!snapshot.cpu.name.is_empty());
        assert!(!snapshot.disks.is_empty(), "expected at least one disk");
        assert!(!snapshot.gpus.is_empty(), "expected at least one GPU");
    }
}
