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
    format!("{value:.1}")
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
    fn formats_percentages_with_one_decimal() {
        assert_eq!(format_percent(0.0), "0.0");
        assert_eq!(format_percent(12.345), "12.3");
        assert_eq!(format_percent(100.0), "100.0");
    }
}
