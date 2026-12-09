//! How readings are written as text. Display-ready strings are all that
//! leaves this crate (§10.5).

/// `1536` bytes as `1.5 KiB`, to three significant figures at most.
pub fn bytes(count: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = count as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{count} B"),
        _ if value >= 100.0 => format!("{value:.0} {}", UNITS[unit]),
        _ if value >= 10.0 => format!("{value:.1} {}", UNITS[unit]),
        _ => format!("{value:.2} {}", UNITS[unit]),
    }
}

/// A rate in bytes a second, `1.2 MiB/s`.
pub fn rate(bytes_per_second: f64) -> String {
    format!("{}/s", bytes(bytes_per_second.max(0.0) as u64))
}

/// Thousandths as a whole percent, `37%`.
pub fn percent(permille: u16) -> String {
    format!("{}%", (permille + 5) / 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_the_largest_unit_that_keeps_the_number_small() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(900), "900 B");
        assert_eq!(bytes(1536), "1.50 KiB");
        assert_eq!(bytes(15 * 1024 * 1024), "15.0 MiB");
        assert_eq!(bytes(200 * 1024 * 1024 * 1024), "200 GiB");
    }

    #[test]
    fn a_rate_is_a_size_per_second_and_never_negative() {
        assert_eq!(rate(2048.0), "2.00 KiB/s");
        assert_eq!(rate(-5.0), "0 B/s");
    }

    #[test]
    fn percent_rounds_to_the_nearest_whole_number() {
        assert_eq!(percent(0), "0%");
        assert_eq!(percent(374), "37%");
        assert_eq!(percent(375), "38%");
        assert_eq!(percent(1000), "100%");
    }
}
