//! Small formatting helpers shared by UI modules.

use minekamp_core::Position;

/// Formats a duration in seconds as a compact human-readable string.
pub fn format_duration(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;

    if days > 0 {
        if hours > 0 {
            format!("{days}d {hours}h")
        } else {
            format!("{days}d")
        }
    } else if hours > 0 {
        if minutes > 0 {
            format!("{hours}h {minutes}m")
        } else {
            format!("{hours}h")
        }
    } else if minutes > 0 {
        format!("{minutes}m")
    } else {
        "<1m".to_string()
    }
}

/// Formats a byte count using binary units with one or two decimals.
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let value = bytes as f64;
    if value >= GIB {
        format!("{:.2} GiB", value / GIB)
    } else if value >= MIB {
        format!("{:.1} MiB", value / MIB)
    } else if value >= KIB {
        format!("{:.1} KiB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats a past timestamp relative to `now` (both Unix seconds).
pub fn format_ago(timestamp_unix: u64, now_unix: u64) -> String {
    if now_unix <= timestamp_unix {
        return "just now".to_string();
    }
    let diff = now_unix - timestamp_unix;
    if diff < 60 {
        "just now".to_string()
    } else if diff < 3_600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86_400 {
        format!("{}h ago", diff / 3_600)
    } else {
        format!("{}d ago", diff / 86_400)
    }
}

/// Formats a Unix timestamp as UTC `HH:MM:SS`.
pub fn format_clock(timestamp_unix: u64) -> String {
    let seconds = timestamp_unix % 86_400;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3_600,
        (seconds % 3_600) / 60,
        seconds % 60
    )
}

/// Formats block coordinates for display.
pub fn format_coords(position: &Position) -> String {
    format!(
        "X {:.0}, Y {:.0}, Z {:.0}",
        position.x, position.y, position.z
    )
}

/// Returns the uppercase initial used for a player avatar placeholder.
pub fn initial(username: &str) -> String {
    username
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_compact() {
        assert_eq!(format_duration(0), "<1m");
        assert_eq!(format_duration(59), "<1m");
        assert_eq!(format_duration(60), "1m");
        assert_eq!(format_duration(3_600), "1h");
        assert_eq!(format_duration(3_900), "1h 5m");
        assert_eq!(format_duration(86_400 + 7_200), "1d 2h");
    }

    #[test]
    fn bytes_use_binary_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024), "3.00 GiB");
    }

    #[test]
    fn relative_times_are_human_readable() {
        assert_eq!(format_ago(100, 100), "just now");
        assert_eq!(format_ago(100, 130), "just now");
        assert_eq!(format_ago(100, 400), "5m ago");
        assert_eq!(format_ago(100, 100 + 7_200), "2h ago");
        assert_eq!(format_ago(100, 100 + 3 * 86_400), "3d ago");
    }

    #[test]
    fn clock_formats_utc_time() {
        assert_eq!(format_clock(0), "00:00:00");
        assert_eq!(format_clock(3_661), "01:01:01");
        assert_eq!(format_clock(86_399), "23:59:59");
    }

    #[test]
    fn coordinates_and_initials_format() {
        let pos = Position::new(128.0, 72.0, -84.0);
        assert_eq!(format_coords(&pos), "X 128, Y 72, Z -84");
        assert_eq!(initial("aria"), "A");
        assert_eq!(initial(""), "?");
    }
}
