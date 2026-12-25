//! Only in builds that tests can drive: windows as large as a test asks for, however small the screen is. Without a
//! monitor that is on, Windows makes do with a screen of 1024 by 768, and lets no window be larger than that.

use gpui_kit::{Window, px, size};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{MINMAXINFO, WM_GETMINMAXINFO};

const LARGEST: i32 = 8000;

/// Lets the window grow beyond the screen, and gives it the size that was asked for.
pub fn than_the_screen(window: &mut Window) {
    let Some(native) = crate::tray::native(window) else { return };
    // SAFETY: a plain call on a window of ours, from its own thread.
    let _ = unsafe { SetWindowSubclass(native, Some(hear), 1, 0) };
    let wanted = std::env::var("GPUI_KIT_DRIVER_SIZE").unwrap_or_default();
    if let Some((Ok(wide), Ok(high))) = wanted.split_once('x').map(|(w, h)| (w.parse::<f32>(), h.parse::<f32>())) {
        window.resize(size(px(wide), px(high)));
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    // SAFETY: what Windows gave us goes on as it is. For this message, it points to the sizes until we return.
    unsafe {
        let answer = DefSubclassProc(window, message, w, l);
        if message == WM_GETMINMAXINFO {
            let most = &mut (*(l.0 as *mut MINMAXINFO)).ptMaxTrackSize;
            (most.x, most.y) = (LARGEST, LARGEST);
        }
        answer
    }
}
