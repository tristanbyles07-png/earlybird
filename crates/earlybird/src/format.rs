use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone};
use gpui_kit::{Hsla, hsla};

pub fn local(ms: u64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms as i64).earliest().unwrap_or_default()
}

pub fn time(ms: u64) -> String {
    local(ms).format("%H:%M").to_string()
}

pub fn day_label(day: NaiveDate) -> String {
    let today = Local::now().date_naive();
    if day == today {
        "Today".into()
    } else if today.pred_opt() == Some(day) {
        "Yesterday".into()
    } else if day.year() == today.year() {
        day.format("%A, %-d %B").to_string()
    } else {
        day.format("%-d %B %Y").to_string()
    }
}

/// Up to two letters standing in for a picture.
pub fn initials(name: &str) -> String {
    let words: Vec<_> = name.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).collect();
    let first = |w: &&str| w.chars().find(|c| c.is_alphanumeric());
    let letters: String = match words.as_slice() {
        [] => name.chars().take(1).collect(),
        [one] => first(one).into_iter().collect(),
        [a, .., b] => [first(a), first(b)].into_iter().flatten().collect(),
    };
    letters.to_uppercase()
}

/// A steady colour for a key or id, so people are easy to tell apart.
pub fn colour(bytes: &[u8; 32]) -> Hsla {
    let hue = u16::from_le_bytes([bytes[0], bytes[1]]) % 360;
    hsla(f32::from(hue) / 360., 0.42, 0.46, 1.)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
