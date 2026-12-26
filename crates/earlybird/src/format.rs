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

/// Those for servers, whose pages are as dark as they go in a dark theme. Yellow would be mud there.
const SERVERS: [u32; 10] =
    [0x5865F2, 0x2D7D46, 0x0F7C78, 0x1F75B8, 0x8E4EC6, 0xBF3B80, 0xC8393C, 0xB3541E, 0x5B7A1E, 0x5C6779];

/// A steady colour for a key or id, so people are easy to tell apart.
pub fn colour(bytes: &[u8; 32]) -> Hsla {
    rgb(COLOURS[usize::from(bytes[0]) % COLOURS.len()]).into()
}

/// The colour of one of our servers. No two have the same, as long as there are not more of them than colours.
pub fn colour_among(id: &[u8; 32], ours: &[[u8; 32]]) -> Hsla {
    let mut ours = ours.to_vec();
    ours.sort_unstable();
    let mut taken = [false; SERVERS.len()];
    for one in ours {
        if taken.iter().all(|taken| *taken) {
            taken = [false; SERVERS.len()];
        }
        let first = usize::from(one[0]) % SERVERS.len();
        let free = (0..SERVERS.len()).map(|n| (first + n) % SERVERS.len()).find(|n| !taken[*n]).unwrap_or(first);
        taken[free] = true;
        if one == *id {
            return rgb(SERVERS[free]).into();
        }
    }
    rgb(SERVERS[usize::from(id[0]) % SERVERS.len()]).into()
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

#[cfg(test)]
mod colour_tests {
    use super::{SERVERS, colour, colour_among};

    #[test]
    fn servers_do_not_share_a_colour_while_there_are_enough() {
        let id = |first: u8, second: u8| {
            let mut id = [0; 32];
            (id[0], id[1]) = (first, second);
            id
        };
        // All of them would have the same one.
        let ours: Vec<_> = (0..SERVERS.len() as u8).map(|n| id(10, n)).collect();
        let mut seen: Vec<_> = ours.iter().map(|one| colour_among(one, &ours)).collect();
        assert_eq!(seen[0], colour(&ours[0]));
        while let Some(one) = seen.pop() {
            assert!(!seen.contains(&one));
        }
        // More of them than colours still have one.
        let many: Vec<_> = (0..30).map(|n| id(n, n)).collect();
        many.iter().for_each(|one| assert!(colour_among(one, &many).a > 0.));
        assert_eq!(colour_among(&id(3, 0), &[]), colour(&id(3, 0)));
    }
}
