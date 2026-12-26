//! Human-readable values.

use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Binary units with Windows' names, so numbers match File Explorer.
pub fn bytes(value: u64) -> String {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    if value < 1024 {
        return format!("{value} B");
    }
    let mut scaled = value as f64 / 1024.0;
    let mut unit = 0;
    // Compared after rounding, so 1023.99 MB is shown as 1.00 GB.
    while scaled >= 999.5 && unit + 1 < UNITS.len() {
        scaled /= 1024.0;
        unit += 1;
    }
    let decimals = if scaled < 9.995 {
        2
    } else if scaled < 99.95 {
        1
    } else {
        0
    };
    format!("{scaled:.decimals$} {}", UNITS[unit])
}

pub fn signed_bytes(value: i64) -> String {
    let sign = if value < 0 { "−" } else { "+" };
    format!("{sign}{}", bytes(value.unsigned_abs()))
}

/// Digits in groups of three.
pub fn count(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// "1 file", "2,000 files".
pub fn counted(value: u64, singular: &str) -> String {
    let plural = if value == 1 { "" } else { "s" };
    format!("{} {singular}{plural}", count(value))
}

pub fn percent(fraction: f32) -> String {
    let value = fraction * 100.0;
    if value > 0.0 && value < 0.1 {
        "<0.1%".to_owned()
    } else if value < 9.95 {
        format!("{value:.1}%")
    } else {
        format!("{value:.0}%")
    }
}

pub fn duration(value: Duration) -> String {
    let total = value.as_secs();
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m {seconds:02}s")
    } else if total >= 10 {
        format!("{seconds}s")
    } else {
        format!("{:.1}s", value.as_secs_f32())
    }
}

/// Deliberately coarse: an estimate should not pretend to be exact.
pub fn remaining(value: Duration) -> String {
    let seconds = value.as_secs();
    match seconds {
        0..=9 => "a few seconds".to_owned(),
        10..=54 => format!("about {} s", seconds.div_ceil(5) * 5),
        55..=3599 => format!("about {} min", seconds.div_ceil(60)),
        _ => format!("about {:.1} h", seconds as f64 / 3600.0),
    }
}

pub fn date(unix_seconds: i64) -> String {
    local(unix_seconds, "%Y-%m-%d")
}

pub fn date_time(unix_seconds: i64) -> String {
    local(unix_seconds, "%Y-%m-%d %H:%M")
}

fn local(unix_seconds: i64, pattern: &str) -> String {
    if unix_seconds <= 0 {
        return "–".to_owned();
    }
    Timestamp::from_second(unix_seconds).map_or_else(
        |_| "–".to_owned(),
        |time| time.to_zoned(TimeZone::system()).strftime(pattern).to_string(),
    )
}

/// "just now", "5 min ago", "3 days ago".
pub fn ago(unix_seconds: i64) -> String {
    let seconds = (Timestamp::now().as_second() - unix_seconds).max(0) as u64;
    match seconds {
        0..=59 => "just now".to_owned(),
        60..=3599 => format!("{} min ago", seconds / 60),
        3600..=86_399 => format!("{} h ago", seconds / 3600),
        _ => format!("{} ago", counted(seconds / 86_400, "day")),
    }
}
