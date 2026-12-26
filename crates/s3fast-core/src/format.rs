pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut val = bytes as f64;
    let mut unit_ix = 0;
    while val >= 1024.0 && unit_ix + 1 < UNITS.len() {
        val /= 1024.0;
        unit_ix += 1;
    }
    if val >= 100.0 {
        format!("{val:.0} {}", UNITS[unit_ix])
    } else if val >= 10.0 {
        format!("{val:.1} {}", UNITS[unit_ix])
    } else {
        format!("{val:.2} {}", UNITS[unit_ix])
    }
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    if bytes_per_sec <= 0.0 {
        return "0 B/s".to_string();
    }
    format!("{}/s", format_bytes(bytes_per_sec as u64))
}

pub fn format_eta(eta_secs: Option<u64>) -> String {
    match eta_secs {
        None => "--".to_string(),
        Some(secs) if secs < 60 => format!("{secs}s"),
        Some(secs) if secs < 3600 => format!("{}m {:02}s", secs / 60, secs % 60),
        Some(secs) => format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_scales_across_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.00 KB");
        assert_eq!(format_bytes(15 * 1024), "15.0 KB");
        assert_eq!(format_bytes(250 * 1024 * 1024), "250 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");
    }

    #[test]
    fn format_speed_and_eta() {
        assert_eq!(format_speed(0.0), "0 B/s");
        assert_eq!(format_speed(-10.0), "0 B/s");
        assert_eq!(format_speed(1024.0 * 1024.0), "1.00 MB/s");

        assert_eq!(format_eta(None), "--");
        assert_eq!(format_eta(Some(42)), "42s");
        assert_eq!(format_eta(Some(125)), "2m 05s");
        assert_eq!(format_eta(Some(3665)), "1h 01m");
    }
}
