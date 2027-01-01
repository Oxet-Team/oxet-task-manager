//! Display formatting helpers that are independent of the UI framework.

const BINARY_UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];

/// Format a byte count using binary units and three significant digits.
///
/// Examples: `512 B`, `1.50 KiB`, `64.0 MiB`, `512 MiB`, `1.50 TiB`.
pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }

    let mut value = bytes as f64;
    let mut unit_index = 0;
    while value >= 1024.0 && unit_index < BINARY_UNITS.len() - 1 {
        value /= 1024.0;
        unit_index += 1;
    }

    let decimals = if value >= 100.0 {
        0
    } else if value >= 10.0 {
        1
    } else {
        2
    };

    format!("{value:.decimals$} {}", BINARY_UNITS[unit_index])
}

/// Format a percentage value without the `%` suffix.
pub fn format_percent(value: f32) -> String {
    format!("{value:.1}", value = value.clamp(0.0, 100.0))
}

/// Format a percentage as a rounded integer with the `%` suffix, for column
/// headers such as `51% CPU`.
pub fn format_percent_header(value: Option<f32>) -> String {
    match value {
        Some(value) if value.is_finite() => format!("{:.0}%", value.clamp(0.0, 100.0)),
        _ => "—".to_string(),
    }
}

/// Format per-process disk throughput in decimal MB/s, switching to GB/s for
/// large values.
pub fn format_disk_rate(bytes_per_sec: f64) -> String {
    let mb_per_sec = if bytes_per_sec.is_finite() {
        bytes_per_sec.max(0.0) / 1_000_000.0
    } else {
        0.0
    };
    if mb_per_sec >= 1000.0 {
        format!("{:.1} GB/s", mb_per_sec / 1000.0)
    } else if mb_per_sec < 0.05 {
        "0.0 MB/s".to_string()
    } else {
        format!("{mb_per_sec:.1} MB/s")
    }
}

/// Format network throughput in Mbps, or an em dash when no baseline exists.
pub fn format_network_rate(megabits_per_sec: Option<f64>) -> String {
    match megabits_per_sec {
        Some(value) if value.is_finite() => format!("{:.1} Mbps", value.max(0.0)),
        _ => "—".to_string(),
    }
}

/// Format GPU utilization, or an em dash when GPU counters are unavailable.
pub fn format_gpu_percent(value: Option<f32>) -> String {
    match value {
        Some(value) if value.is_finite() => format!("{:.1}%", value.clamp(0.0, 100.0)),
        _ => "—".to_string(),
    }
}

/// Format measured CPU package power for a column header, such as `29 W`.
pub fn format_power_watts_header(value: Option<f32>) -> String {
    match value {
        Some(value) if value.is_finite() && value >= 0.0 => {
            if value < 10.0 {
                format!("{value:.1} W")
            } else {
                format!("{value:.0} W")
            }
        }
        _ => "—".to_string(),
    }
}

/// Format estimated per-process CPU power, always prefixed with `~` to mark it
/// as an estimate.
pub fn format_estimated_watts(value: Option<f32>) -> String {
    match value {
        Some(value) if value.is_finite() && value >= 0.0 => {
            if value >= 100.0 {
                format!("~{value:.0} W")
            } else {
                format!("~{value:.1} W")
            }
        }
        _ => "—".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;
    const TIB: u64 = 1024 * GIB;

    #[test]
    fn formats_bytes_with_three_significant_digits() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(KIB), "1.00 KiB");
        assert_eq!(format_bytes(1536), "1.50 KiB");
        assert_eq!(format_bytes(64 * MIB), "64.0 MiB");
        assert_eq!(format_bytes(512 * MIB), "512 MiB");
        assert_eq!(format_bytes(GIB), "1.00 GiB");
        assert_eq!(format_bytes(TIB), "1.00 TiB");
    }

    #[test]
    fn formats_percentages() {
        assert_eq!(format_percent(0.0), "0.0");
        assert_eq!(format_percent(12.345), "12.3");
        assert_eq!(format_percent(100.0), "100.0");
        assert_eq!(format_percent_header(Some(50.6)), "51%");
        assert_eq!(format_percent_header(None), "—");
        assert_eq!(format_percent_header(Some(180.0)), "100%");
    }

    #[test]
    fn formats_rates() {
        assert_eq!(format_disk_rate(0.0), "0.0 MB/s");
        assert_eq!(format_disk_rate(120_000.0), "0.1 MB/s");
        assert_eq!(format_disk_rate(1_500_000.0), "1.5 MB/s");
        assert_eq!(format_disk_rate(1_500_000_000.0), "1.5 GB/s");
        assert_eq!(format_disk_rate(f64::NAN), "0.0 MB/s");

        assert_eq!(format_network_rate(Some(1.7)), "1.7 Mbps");
        assert_eq!(format_network_rate(Some(0.0)), "0.0 Mbps");
        assert_eq!(format_network_rate(None), "—");
        assert_eq!(format_gpu_percent(Some(6.5)), "6.5%");
        assert_eq!(format_gpu_percent(None), "—");

        assert_eq!(format_power_watts_header(Some(28.7)), "29 W");
        assert_eq!(format_power_watts_header(Some(4.26)), "4.3 W");
        assert_eq!(format_power_watts_header(None), "—");
        assert_eq!(format_power_watts_header(Some(-1.0)), "—");

        assert_eq!(format_estimated_watts(Some(0.0)), "~0.0 W");
        assert_eq!(format_estimated_watts(Some(2.44)), "~2.4 W");
        assert_eq!(format_estimated_watts(Some(125.3)), "~125 W");
        assert_eq!(format_estimated_watts(None), "—");
        assert_eq!(format_estimated_watts(Some(f32::NAN)), "—");
    }
}
