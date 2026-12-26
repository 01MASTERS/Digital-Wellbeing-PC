//! Times and dates as people read them.

use chrono::{Local, NaiveDate, NaiveTime};

use crate::model::Time;
use crate::win;

/// "5h 42m", "42m", "under 1m"
pub fn short(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round() as u64;
    match (minutes / 60, minutes % 60) {
        (0, 0) if seconds >= 1.0 => "under 1m".into(),
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// "54%", or "<1%" for what would round to nothing.
pub fn percent(share: f64) -> String {
    match (share * 100.0).round() as u32 {
        0 if share > 0.0 => "<1%".into(),
        whole => format!("{whole}%"),
    }
}

/// Time left: "24:05", or "1h 20m" for longer waits.
pub fn countdown(until: Time, now: Time) -> String {
    let seconds = (until - now).num_seconds().max(0);
    if seconds < 3600 { format!("{}:{:02}", seconds / 60, seconds % 60) } else { short(seconds as f64) }
}

/// "10:30 PM" or "22:30", following the Windows setting.
pub fn clock(time: NaiveTime) -> String {
    time.format(if win::uses_24_hour_clock() { "%H:%M" } else { "%-I:%M %p" }).to_string()
}

pub fn clock_at(time: Time) -> String {
    clock(time.with_timezone(&Local).time())
}

pub fn hour(hour: usize) -> String {
    let format = if win::uses_24_hour_clock() { "%H:00" } else { "%-I %p" };
    NaiveTime::from_hms_opt(hour as u32 % 24, 0, 0).unwrap_or_default().format(format).to_string()
}

pub fn day(day: NaiveDate, today: NaiveDate) -> String {
    match (today - day).num_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => day.format("%A, %-d %B").to_string(),
    }
}

/// "20 – 26 December", "28 Nov – 4 Dec"
pub fn range(from: NaiveDate, to: NaiveDate) -> String {
    use chrono::Datelike;
    if from.month() == to.month() {
        format!("{} – {}", from.day(), to.format("%-d %B"))
    } else {
        format!("{} – {}", from.format("%-d %b"), to.format("%-d %b"))
    }
}

pub fn plural(count: u32, unit: &str) -> String {
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        for (seconds, text) in
            [(0.0, "0m"), (12.0, "under 1m"), (90.0, "2m"), (2700.0, "45m"), (3600.0, "1h"), (20520.0, "5h 42m")]
        {
            assert_eq!(short(seconds), text);
        }
        assert_eq!([0.0, 0.004, 0.006, 0.536, 1.0].map(percent), ["0%", "<1%", "1%", "54%", "100%"]);
        let now = chrono::Utc::now();
        assert_eq!(countdown(now + chrono::Duration::seconds(1445), now), "24:05");
        assert_eq!(countdown(now + chrono::Duration::minutes(80), now), "1h 20m");
        assert_eq!(countdown(now - chrono::Duration::minutes(1), now), "0:00");
    }
}
