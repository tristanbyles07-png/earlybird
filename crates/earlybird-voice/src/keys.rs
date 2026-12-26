//! Keys that work whichever program is in front: one to hold to talk, and those that mute, deafen or leave. Only the ones
//! that were chosen are ever asked about, and nothing about them is kept.

use std::sync::atomic::{AtomicU16, Ordering};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyNameTextW, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
};

/// A key or a button of the mouse, by the number Windows has for it.
pub type KeyCode = u16;

/// Nobody types with this one.
pub const RIGHT_CTRL: KeyCode = 0xA3;
/// The buttons on the side of a mouse, which go back and forward in a browser.
pub const SIDE_BACK: KeyCode = 0x05;
pub const SIDE_FORWARD: KeyCode = 0x06;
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

/// Ctrl, Shift and Alt, each on both sides.
const MODIFIERS: std::ops::RangeInclusive<KeyCode> = 0xA0..=0xA5;
const RIGHT_ALT: KeyCode = 0xA5;
/// The one that opens the start menu, on both sides, and the one for menus.
const WINDOWS: std::ops::RangeInclusive<KeyCode> = 0x5B..=0x5D;

/// A key, and which of Ctrl, Alt and Shift are held with it. One of those can be the key itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: KeyCode,
}

impl Chord {
    /// Whether it is held now. What else is held does not matter: in a game, one may be running at the time.
    pub fn is_down(self, is_down: impl Fn(KeyCode) -> bool) -> bool {
        let either = |wanted: bool, left: KeyCode| !wanted || is_down(left) || is_down(left + 1);
        is_down(self.key) && either(self.ctrl, 0xA2) && either(self.alt, 0xA4) && either(self.shift, 0xA0)
    }

    /// How it is kept: what is held with it, and its number.
    pub fn to_text(self) -> String {
        let held = [(self.ctrl, "ctrl+"), (self.alt, "alt+"), (self.shift, "shift+")];
        held.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect::<String>() + &self.key.to_string()
    }

    pub fn from_text(text: &str) -> Option<Self> {
        let (held, key) = text.rsplit_once('+').unwrap_or(("", text));
        let with = |name| held.split('+').any(|one| one == name);
        let key = key.parse().ok().filter(|key| can_be_held(*key))?;
        Some(Self { ctrl: with("ctrl"), alt: with("alt"), shift: with("shift"), key })
    }

    pub fn name(self) -> String {
        let held = [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")];
        held.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect::<String>() + &name(self.key)
    }
}

/// Waits for somebody to press what they choose.
pub struct Choosing {
    /// What was held when this began, such as the button that began it.
    before: Vec<KeyCode>,
    /// Those of Ctrl, Alt and Shift that went down since.
    held: Vec<KeyCode>,
}

impl Choosing {
    pub fn new(now: Vec<KeyCode>) -> Self {
        Self { before: now, held: Vec::new() }
    }

    /// Takes what is held now, and gives what was chosen once that is clear. With only Ctrl, Alt or Shift, that is when
    /// they are let go of, as another key may follow until then.
    pub fn hear(&mut self, now: &[KeyCode]) -> Option<Chord> {
        self.before.retain(|key| now.contains(key));
        let new: Vec<_> = now.iter().copied().filter(|key| !self.before.contains(key)).collect();
        let held = |side: KeyCode| new.contains(&side) || new.contains(&(side + 1));
        if let Some(key) = new.iter().copied().find(|key| !MODIFIERS.contains(key) && !WINDOWS.contains(key)) {
            return Some(Chord { ctrl: held(0xA2), alt: held(0xA4), shift: held(0xA0), key });
        }
        let new = new.into_iter().filter(|key| MODIFIERS.contains(key)).collect::<Vec<_>>();
        if new.is_empty() {
            // The right Alt key brings the left Ctrl key along.
            let one = self.held.iter().find(|key| **key == RIGHT_ALT).or(self.held.first());
            return one.map(|key| Chord { key: *key, ..Default::default() });
        }
        for key in new {
            if !self.held.contains(&key) {
                self.held.push(key);
            }
        }
        None
    }
}

/// All that is held now and can be chosen.
pub fn all_held() -> Vec<KeyCode> {
    (FIRST..=LAST).filter(|key| can_be_held(*key) && is_down(*key)).collect()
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
    fn a_chord_is_kept_and_found_again() {
        for chord in [
            Chord { key: 0x78, ..Default::default() },
            Chord { ctrl: true, shift: true, key: 0x4D, ..Default::default() },
            Chord { alt: true, key: 0x05, ..Default::default() },
        ] {
            assert_eq!(Chord::from_text(&chord.to_text()), Some(chord));
        }
        assert_eq!(Chord { ctrl: true, shift: true, key: 0x4D, ..Default::default() }.to_text(), "ctrl+shift+77");
        for wrong in ["", "ctrl+", "ctrl+1", "27", "M", "99999"] {
            assert_eq!(Chord::from_text(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_chord_is_down_with_what_belongs_to_it() {
        let chord = Chord { ctrl: true, key: 0x78, ..Default::default() };
        let down = |held: &[KeyCode]| chord.is_down(|key| held.contains(&key));
        assert!(down(&[LEFT_CTRL, 0x78]) && down(&[RIGHT_CTRL, 0x78, 0xA0, 0x57]));
        assert!(!down(&[0x78]) && !down(&[LEFT_CTRL]) && !down(&[]));
    }

    #[test]
    fn choosing_waits_until_it_is_clear() {
        // Enter pressed the button, and is still held.
        let mut choosing = Choosing::new(vec![0x0D]);
        assert_eq!(choosing.hear(&[0x0D]), None);
        assert_eq!(choosing.hear(&[LEFT_CTRL]), None);
        let both = Chord { ctrl: true, key: 0x78, ..Default::default() };
        assert_eq!(choosing.hear(&[0x78, LEFT_CTRL]), Some(both));
        // Only one of Ctrl, Alt or Shift.
        let mut choosing = Choosing::new(Vec::new());
        assert_eq!(choosing.hear(&[LEFT_CTRL, RIGHT_ALT]), None);
        assert_eq!(choosing.hear(&[]), Some(Chord { key: RIGHT_ALT, ..Default::default() }));
        // A button of the mouse, and never the Windows key.
        let mut choosing = Choosing::new(Vec::new());
        assert_eq!(choosing.hear(&[0x5B]), None);
        assert_eq!(choosing.hear(&[0x05]), Some(Chord { key: 0x05, ..Default::default() }));
    }

    #[test]
    fn what_is_needed_for_other_things_cannot_be_chosen() {
        assert!([0x00, 0x01, 0x02, 0x10, 0x11, 0x12, ESCAPE, 0xFF].iter().all(|key| !can_be_held(*key)));
        assert!([0x04, 0x05, 0x70, 0x41, LEFT_CTRL, RIGHT_CTRL].iter().all(|key| can_be_held(*key)));
    }
}
