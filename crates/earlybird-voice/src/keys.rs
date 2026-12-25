//! Keys one holds to talk, whichever program is in front. Only the one that was chosen is ever asked about, and nothing
//! about it is kept.

use std::sync::atomic::{AtomicU16, Ordering};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyNameTextW, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
};

/// A key or a button of the mouse, by the number Windows has for it.
pub type KeyCode = u16;

/// Nobody types with this one.
pub const RIGHT_CTRL: KeyCode = 0xA3;
/// Comes along with the right Alt key on many keyboards.
const LEFT_CTRL: KeyCode = 0xA2;
const ESCAPE: KeyCode = 0x1B;
/// The three buttons a mouse has at least are in front of the keys. Two of them are needed for other things.
const FIRST: KeyCode = 0x04;
const LAST: KeyCode = 0xDF;
/// Shift, Ctrl and Alt, whichever side. The sides have numbers of their own.
const EITHER_SIDE: std::ops::RangeInclusive<KeyCode> = 0x10..=0x12;

/// The key that is held as far as tests are concerned, or zero.
static PRETENDED: AtomicU16 = AtomicU16::new(0);

/// For tests, which leave the real keyboard alone.
pub fn pretend(held: Option<KeyCode>) {
    PRETENDED.store(held.unwrap_or(0), Ordering::Relaxed);
}

pub fn pretended() -> Option<KeyCode> {
    Some(PRETENDED.load(Ordering::Relaxed)).filter(|key| *key != 0)
}

pub fn is_down(key: KeyCode) -> bool {
    // SAFETY: takes any number, and gives a number back.
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

pub fn is_escape_down() -> bool {
    is_down(ESCAPE)
}

/// Whether one can hold it to talk.
pub fn can_be_held(key: KeyCode) -> bool {
    (FIRST..=LAST).contains(&key) && !EITHER_SIDE.contains(&key) && key != ESCAPE
}

/// Which of those are held now, for choosing one.
pub fn held() -> Vec<KeyCode> {
    let mut held: Vec<_> = (FIRST..=LAST).filter(|key| can_be_held(*key) && is_down(*key)).collect();
    if held.len() > 1 {
        held.retain(|key| *key != LEFT_CTRL);
    }
    held
}

/// What is written on it, as Windows says it for the keyboard in use.
pub fn name(key: KeyCode) -> String {
    match key {
        0x04 => return "Middle mouse button".into(),
        0x05 => return "Mouse button 4".into(),
        0x06 => return "Mouse button 5".into(),
        _ => {}
    }
    let mut name = [0u16; 64];
    // SAFETY: both only read the numbers given, and the second writes no more than `name` holds.
    let length = unsafe {
        let scan = MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC_EX);
        // Keys that came with later keyboards are marked by what is in front.
        let later = u32::from(scan >> 8 == 0xE0);
        GetKeyNameTextW(((scan & 0xFF) << 16 | later << 24) as i32, &mut name)
    };
    match usize::try_from(length) {
        Ok(length) if length > 0 => String::from_utf16_lossy(&name[..length]),
        _ => format!("Key {key}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_names() {
        // What they are called depends on the keyboard, but not that they are told apart.
        let names = [RIGHT_CTRL, LEFT_CTRL, 0x05, 0x70, 0x41].map(name);
        for (n, name) in names.iter().enumerate() {
            assert!(!name.is_empty() && !names[..n].contains(name), "{names:?}");
        }
    }

    #[test]
    fn what_is_needed_for_other_things_cannot_be_chosen() {
        assert!([0x00, 0x01, 0x02, 0x10, 0x11, 0x12, ESCAPE, 0xFF].iter().all(|key| !can_be_held(*key)));
        assert!([0x04, 0x05, 0x70, 0x41, LEFT_CTRL, RIGHT_CTRL].iter().all(|key| can_be_held(*key)));
    }
}
