use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone};
use gpui_kit::{Hsla, rgb};

pub fn local(ms: u64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms as i64).earliest().unwrap_or_default()
}

pub fn time(ms: u64) -> String {
    local(ms).format("%H:%M").to_string()
}

/// When something was said, for beside a name.
pub fn moment(ms: u64) -> String {
    let at = local(ms);
    match day_label(at.date_naive()).as_str() {
        day @ ("Today" | "Yesterday") => format!("{day} at {}", time(ms)),
        _ => at.format("%-d %b %Y, %H:%M").to_string(),
    }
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

/// Colours that white letters are easy to read on.
const COLOURS: [u32; 10] =
    [0x5865F2, 0x2D7D46, 0x0F7C78, 0x1F75B8, 0x8E4EC6, 0xBF3B80, 0xC8393C, 0xB3541E, 0x916410, 0x5C6779];

/// A steady colour for a key or id, so people are easy to tell apart.
pub fn colour(bytes: &[u8; 32]) -> Hsla {
    rgb(COLOURS[usize::from(bytes[0]) % COLOURS.len()]).into()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads an id written by `hex`.
pub fn unhex(text: &str) -> Option<[u8; 32]> {
    let mut id = [0; 32];
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    for (n, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * n..2 * n + 2], 16).ok()?;
    }
    Some(id)
}
