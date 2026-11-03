//! Playback timestamps.

use std::time::Duration;

pub fn format_timestamp(duration: Duration) -> String {
    let total = duration.as_secs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// Accepts `ss`, `ss.s`, `m:ss`, `mm:ss.s`, and `h:mm:ss`.
pub fn parse_timestamp(input: &str) -> Option<Duration> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    let (clock, frac) = text.split_once('.').unwrap_or((text, ""));
    let millis = if frac.is_empty() {
        0
    } else {
        let digits: String = frac.chars().take(3).collect();
        let padded = format!("{digits:0<3}");
        padded.parse::<u64>().ok()?
    };
    let parts: Vec<&str> = clock.split(':').collect();
    if parts.len() > 3 || parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    let numbers = parts
        .iter()
        .map(|part| part.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    let seconds = match numbers.as_slice() {
        [seconds] => *seconds,
        [minutes, seconds] if *seconds < 60 => minutes * 60 + seconds,
        [hours, minutes, seconds] if *minutes < 60 && *seconds < 60 => {
            hours * 3600 + minutes * 60 + seconds
        }
        _ => return None,
    };
    Some(Duration::from_millis(seconds * 1000 + millis))
}

pub fn format_bytes(size: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = size as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{size} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_short_and_long_times() {
        assert_eq!(format_timestamp(Duration::from_secs(5)), "00:05");
        assert_eq!(format_timestamp(Duration::from_secs(65)), "01:05");
        assert_eq!(format_timestamp(Duration::from_secs(3661)), "1:01:01");
    }

    #[test]
    fn parses_clock_values() {
        assert_eq!(parse_timestamp("90"), Some(Duration::from_secs(90)));
        assert_eq!(parse_timestamp("1:02"), Some(Duration::from_secs(62)));
        assert_eq!(
            parse_timestamp("1:02.5"),
            Some(Duration::from_millis(62_500))
        );
        assert_eq!(parse_timestamp("1:02:03"), Some(Duration::from_secs(3723)));
        assert_eq!(parse_timestamp("1:99"), None);
        assert_eq!(parse_timestamp(""), None);
    }
}
