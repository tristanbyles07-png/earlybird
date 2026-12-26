//! What makes Earlybird easier to use for whoever needs it: everything larger or smaller, no movement, colours that stand
//! out more, and a ring around what the keyboard is on. What nobody chose here is as it is set in Windows.

use std::sync::atomic::{AtomicU32, Ordering};

use earlybird_core::Node;
use gpui_kit::prelude::*;
use gpui_kit::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsZoomed, MINMAXINFO, PostMessageW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
    SPI_SETNONCLIENTMETRICS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_ACTION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowPos, SystemParametersInfoW, WM_APP, WM_DPICHANGED, WM_GETMINMAXINFO,
    WM_NCDESTROY, WM_SETTINGCHANGE,
};
use windows::core::w;

use crate::app::Earlybird;
use crate::memory::SMALLEST;
use crate::theme::palette;
use crate::tray;

/// The settings that hold what somebody chose.
const SIZE: &str = "ease/size";
const CALM: &str = "ease/calm";
const STRONG: &str = "ease/contrast";

/// How large everything can be, in hundredths of what it usually is.
pub const SIZES: [u32; 8] = [80, 90, 100, 110, 125, 150, 175, 200];
const USUAL: u32 = 100;

/// What applies, whether it was chosen here or comes from Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ease {
    pub size: u32,
    /// Nothing moves by itself.
    pub calm: bool,
    /// Words and lines stand out more.
    pub strong: bool,
}

impl Global for Ease {}

/// The nearest size there is that is not larger. Nothing sensible is the usual one.
fn nearest(size: u32) -> u32 {
    SIZES.into_iter().rev().find(|one| *one <= size).unwrap_or(USUAL)
}

/// One size up or down.
fn step(size: u32, up: bool) -> u32 {
    let next =
        if up { SIZES.into_iter().find(|one| *one > size) } else { SIZES.into_iter().rev().find(|one| *one < size) };
    next.unwrap_or(size)
}

/// The largest size, up to `wanted`, with which the smallest window still fits in this much room on a screen.
fn that_fits(wanted: u32, wide: f32, high: f32) -> u32 {
    let fits = |size: &u32| {
        let by = *size as f32 / 100.;
        SMALLEST.width.as_f32() * by <= wide && SMALLEST.height.as_f32() * by <= high
    };
    // On a screen that is too small even for the usual size, that is what it is.
    SIZES.into_iter().rev().filter(|size| *size <= wanted).find(|size| *size <= USUAL || fits(size)).unwrap_or(USUAL)
}

/// Asks Windows for one of its settings. Tests are the same on every PC, so they never ask.
fn windows_says<T: Default>(what: SYSTEM_PARAMETERS_INFO_ACTION, mut answer: T) -> Option<T> {
    if cfg!(feature = "driver") {
        return None;
    }
    let bytes = u32::try_from(size_of::<T>()).ok()?;
    let into = std::ptr::from_mut(&mut answer).cast();
    // SAFETY: both callers give what this setting is written into, which stays there until the call is over.
    unsafe { SystemParametersInfoW(what, bytes, Some(into), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.ok()?;
    Some(answer)
}

/// How large text is in Windows, from its accessibility settings: 100 to 225.
fn windows_text_size() -> u32 {
    let (mut size, mut bytes) = (USUAL, 4);
    if cfg!(feature = "driver") {
        return size;
    }
    let (key, name) = (w!(r"Software\Microsoft\Accessibility"), w!("TextScaleFactor"));
    let into = Some(std::ptr::from_mut(&mut size).cast());
    // SAFETY: the value is written to `size`, which has the four bytes that we say it has.
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, into, Some(&mut bytes)) };
    if found.is_ok() { size } else { USUAL }
}

fn windows_is_calm() -> bool {
    windows_says(SPI_GETCLIENTAREAANIMATION, 1i32) == Some(0)
}

fn windows_is_strong() -> bool {
    let empty = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    windows_says(SPI_GETHIGHCONTRAST, empty).is_some_and(|found| found.dwFlags.contains(HCF_HIGHCONTRASTON))
}

/// What applies for whoever this copy belongs to.
pub fn kept(node: Option<&Node>) -> Ease {
    let setting = |key: &str| node.and_then(|node| node.setting(key));
    let turned = |key: &str, otherwise: fn() -> bool| match setting(key).as_deref() {
        Some("on") => true,
        Some("off") => false,
        _ => otherwise(),
    };
    let size = setting(SIZE).and_then(|size| size.parse().ok()).unwrap_or_else(windows_text_size);
    Ease { size: nearest(size), calm: turned(CALM, windows_is_calm), strong: turned(STRONG, windows_is_strong) }
}

/// Before the first window opens.
pub fn start(node: Option<&Node>, cx: &mut App) {
    let ease = kept(node);
    WANTED.store(ease.size, Ordering::Relaxed);
    cx.set_reduce_motion(ease.calm);
    cx.set_global(ease);
}

impl Earlybird {
    fn use_ease(&mut self, key: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.client.node().set_setting(key, value);
        start(Some(&self.client.node()), cx);
        self.dress(window, cx);
        self.report(result, window, cx);
        for window in cx.windows() {
            // The one we are in answers for itself.
            let _ = window.update(cx, |_, window, _| ask_to_grow(window, false));
        }
        ask_to_grow(window, false);
        cx.refresh_windows();
    }

    pub fn use_size(&mut self, size: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.use_ease(SIZE, &size.to_string(), window, cx);
    }

    pub fn step_size(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        // From what is seen: a size may be chosen that has no room on this screen.
        let now = shown(window);
        let next = step(now, up);
        if !up || next <= largest(window) && next != now {
            return self.use_size(next, window, cx);
        }
        use gpui_kit::component::WindowExt;
        let text = "There is no room on this screen for anything larger.";
        window.push_notification(gpui_kit::component::notification::Notification::info(text), cx);
    }

    pub fn use_calm(&mut self, calm: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.use_ease(CALM, if calm { "on" } else { "off" }, window, cx);
    }

    pub fn use_strong(&mut self, strong: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.use_ease(STRONG, if strong { "on" } else { "off" }, window, cx);
    }
}

// The toolkit draws everything as large as Windows says that a window is to be: that is how it follows the size set for
// a screen. So we tell it another size, in the words of Windows, and all that is in the window goes with it, down to the
// thinnest line. The window itself stays as large as it was.

/// The size that was chosen. Every window follows it.
static WANTED: AtomicU32 = AtomicU32::new(USUAL);
/// Asks a window to take on the size that is wanted now.
const GROW: u32 = WM_APP + 0x45;
const HOOK: usize = 2;
/// How many dots there are to an inch at the usual size.
const INCH: f32 = 96.;

/// The room for a window on the screen it is on, and how many dots there are to an inch.
fn screen(window: HWND) -> Option<(RECT, u32)> {
    let mut found = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: plain calls on a window of ours. The answer says how large it is.
    unsafe {
        let there = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut found).as_bool();
        there.then(|| (found.rcWork, GetDpiForWindow(window).max(1)))
    }
}

/// How large everything can be on the screen that a window is on, up to `wanted`.
fn size_on(window: HWND, dpi: u32, wanted: u32) -> u32 {
    // The screen that tests have may be any size.
    if cfg!(feature = "driver") {
        return wanted;
    }
    let Some((room, _)) = screen(window) else { return USUAL };
    let by = dpi as f32 / INCH;
    that_fits(wanted, (room.right - room.left) as f32 / by, (room.bottom - room.top) as f32 / by)
}

/// How large everything is in this window.
pub fn shown(window: &Window) -> u32 {
    let wanted = WANTED.load(Ordering::Relaxed);
    let native = tray::native(window);
    native.and_then(|window| Some(size_on(window, screen(window)?.1, wanted))).unwrap_or(wanted)
}

/// How large everything can be on this window's screen.
pub fn largest(window: &Window) -> u32 {
    let native = tray::native(window);
    native.and_then(|window| Some(size_on(window, screen(window)?.1, SIZES[SIZES.len() - 1]))).unwrap_or(USUAL)
}

/// Has a window follow the size that was chosen, from now on. One that just opened with a size of its own grows with it.
pub fn follow(window: &Window, grows: bool) {
    let Some(native) = tray::native(window) else { return };
    // SAFETY: a plain call on a window of ours, from its own thread.
    let _ = unsafe { SetWindowSubclass(native, Some(hear), HOOK, 0) };
    if WANTED.load(Ordering::Relaxed) != USUAL {
        ask_to_grow(window, grows);
    }
}

/// Not at once: the toolkit is in the middle of something, and would not hear it.
fn ask_to_grow(window: &Window, itself: bool) {
    if let Some(native) = tray::native(window) {
        // SAFETY: a plain call on a window of ours.
        let _ = unsafe { PostMessageW(Some(native), GROW, WPARAM(usize::from(itself)), LPARAM(0)) };
    }
}

/// Moves a window that sticks out over the edge of the screen back onto it, if it fits.
fn kept_on(place: RECT, room: RECT) -> RECT {
    let along = |from: i32, to: i32, first: i32, last: i32| {
        let back = (to - last).max(0).min((from - first).max(0));
        (from - back, to - back)
    };
    let (left, right) = along(place.left, place.right, room.left, room.right);
    let (top, bottom) = along(place.top, place.bottom, room.top, room.bottom);
    RECT { left, top, right, bottom }
}

/// So many percent of this, to the nearest whole one: a tenth larger than 96 is 106, not 105.
fn times(dpi: u32, percent: u32) -> u32 {
    (dpi * percent + 50) / 100
}

/// Tells the toolkit how large everything is in a window, which goes to `place`.
///
/// # Safety
/// Only from the window's own thread, while it hears a message.
unsafe fn resize(window: HWND, dpi: u32, place: RECT) -> LRESULT {
    // SAFETY: as said above. `place` is there until all of these are over.
    unsafe {
        let told = times(dpi, size_on(window, dpi, WANTED.load(Ordering::Relaxed)));
        let words = WPARAM((told | told << 16) as usize);
        let answer = DefSubclassProc(window, WM_DPICHANGED, words, LPARAM(&raw const place as isize));
        // It takes the frame for that much larger too, which Windows draws as it always does. This has it look again.
        DefSubclassProc(window, WM_SETTINGCHANGE, WPARAM(SPI_SETNONCLIENTMETRICS.0 as usize), LPARAM(0));
        let _ = SetWindowPos(
            window,
            None,
            place.left,
            place.top,
            place.right - place.left,
            place.bottom - place.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        answer
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    // SAFETY: on the window's own thread. What Windows gave us goes on as it is, and for each of these messages it points
    // to what is said until we return.
    unsafe {
        match message {
            GROW => {
                let mut place = RECT::default();
                let Some((room, dpi)) = screen(window) else { return LRESULT(0) };
                if GetWindowRect(window, &mut place).is_err() {
                    return LRESULT(0);
                }
                if !IsZoomed(window).as_bool() {
                    if w.0 != 0 {
                        let size = size_on(window, dpi, WANTED.load(Ordering::Relaxed)) as i32;
                        place.right = place.left + (place.right - place.left) * size / 100;
                        place.bottom = place.top + (place.bottom - place.top) * size / 100;
                    }
                    place = kept_on(place, room);
                }
                let answer = resize(window, dpi, place);
                // It may have had to grow, as it has a least size, and that may have taken it over the edge.
                if !IsZoomed(window).as_bool() && GetWindowRect(window, &mut place).is_ok() {
                    let kept = kept_on(place, room);
                    if kept != place {
                        let _ = SetWindowPos(
                            window,
                            None,
                            kept.left,
                            kept.top,
                            0,
                            0,
                            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
                        );
                    }
                }
                answer
            }
            WM_DPICHANGED if !IsZoomed(window).as_bool() => {
                resize(window, (w.0 & 0xFFFF) as u32, *(l.0 as *const RECT))
            }
            WM_DPICHANGED => {
                // One that fills the screen finds its own place there.
                let dpi = (w.0 & 0xFFFF) as u32;
                let told = times(dpi, size_on(window, dpi, WANTED.load(Ordering::Relaxed)));
                DefSubclassProc(window, message, WPARAM((told | told << 16) as usize), l)
            }
            WM_GETMINMAXINFO => {
                let answer = DefSubclassProc(window, message, w, l);
                // Never larger than the screen, or its buttons could not be reached.
                if let Some((room, _)) = screen(window) {
                    let least = &mut (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize;
                    least.x = least.x.min(room.right - room.left);
                    least.y = least.y.min(room.bottom - room.top);
                }
                answer
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(window, Some(hear), HOOK);
                DefSubclassProc(window, message, w, l)
            }
            _ => DefSubclassProc(window, message, w, l),
        }
    }
}

/// The ring around what the keyboard is on. It lies inside: what is around may cut off anything outside, and what can be
/// seen through would be filled by it.
fn ring(colour: Hsla) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: colour,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: true,
    }]
}

/// For what is clicked but is no button of the toolkit.
pub trait Reachable: StatefulInteractiveElement + Styled + Sized {
    /// Has Tab stop here, Enter and Space click it, and screen readers say that it can be clicked.
    fn reachable(self, cx: &App) -> Self {
        self.reachable_in(palette(cx).bright)
    }

    /// The same with a ring of this colour, where it is not the page that lies behind.
    fn reachable_in(self, colour: Hsla) -> Self {
        self.role(Role::Button).tab_index(0).focus_visible(move |style| style.shadow(ring(colour)))
    }
}

impl<E: StatefulInteractiveElement + Styled + Sized> Reachable for E {}

#[cfg(test)]
mod tests {
    use earlybird_core::Node;
    use windows::Win32::Foundation::RECT;

    use super::{CALM, Ease, SIZE, SIZES, STRONG, kept, kept_on, nearest, step, that_fits, times};

    #[test]
    fn sizes_go_up_and_down_and_no_further() {
        assert_eq!((step(100, true), step(100, false)), (110, 90));
        assert_eq!([(96, 100), (96, 110), (120, 125), (144, 80)].map(|(dpi, by)| times(dpi, by)), [96, 106, 150, 115]);
        assert_eq!((step(200, true), step(80, false)), (200, 80));
        // From one that a later version may have.
        assert_eq!((step(130, true), step(130, false)), (150, 125));
        assert_eq!([0, 79, 100, 124, 225, 9999].map(nearest), [100, 100, 100, 110, 200, 200]);
    }

    #[test]
    fn nothing_gets_larger_than_the_screen_has_room_for() {
        assert_eq!(that_fits(200, 1920., 1040.), 175);
        assert_eq!(that_fits(200, 2560., 1400.), 200);
        assert_eq!(that_fits(150, 2560., 1400.), 150);
        assert_eq!(that_fits(200, 1280., 680.), 110);
        assert_eq!(that_fits(200, 800., 500.), 100);
        assert_eq!(that_fits(80, 800., 500.), 80);
    }

    #[test]
    fn a_window_stays_on_the_screen() {
        let of = |left, top, right, bottom| RECT { left, top, right, bottom };
        let room = of(0, 0, 1000, 800);
        assert_eq!(kept_on(of(600, 100, 1200, 400), room), of(400, 100, 1000, 400));
        assert_eq!(kept_on(of(10, 10, 500, 400), room), of(10, 10, 500, 400));
        assert_eq!(kept_on(of(50, 0, 1200, 900), room), of(0, 0, 1150, 900), "one too large starts at the edge");
    }

    #[test]
    fn what_was_chosen_comes_before_what_windows_says() {
        let dir = tempfile::tempdir().unwrap();
        let node = Node::open(dir.path()).unwrap();
        for (key, value) in [(SIZE, "150"), (CALM, "on"), (STRONG, "off")] {
            node.set_setting(key, value).unwrap();
        }
        assert_eq!(kept(Some(&node)), Ease { size: 150, calm: true, strong: false });
        node.set_setting(SIZE, "enormous").unwrap();
        assert!(SIZES.contains(&kept(Some(&node)).size));
    }
}
