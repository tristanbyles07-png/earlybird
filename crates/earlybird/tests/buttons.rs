//! The three buttons in the corner of the window: Windows itself asks what is under the pointer there, and clicks them. So
//! this asks and clicks as Windows does, which the driver goes around. Run it with
//!
//! `cargo test -p earlybird --features driver --test buttons -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, HTCAPTION, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, IsIconic, IsZoomed, PostMessageW, SW_SHOWNOACTIVATE,
    SendMessageW, ShowWindow, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
};

const SIZE: (u32, u32) = (1100, 760);

/// Where something this far from the upper right corner of the window is on the screen, as Windows writes it.
fn spot(desk: &Desk, window: HWND, from_right: f64, from_top: f64) -> LPARAM {
    let (width, _) = desk.shape();
    let mut inside = RECT::default();
    // SAFETY: a plain call that fills in what it is given.
    unsafe { GetClientRect(window, &mut inside) }.unwrap();
    let scale = f64::from(inside.right) / width;
    let mut at = POINT { x: ((width - from_right) * scale) as i32, y: (from_top * scale) as i32 };
    // SAFETY: a plain call that changes what it is given.
    assert!(unsafe { ClientToScreen(window, &mut at) }.as_bool());
    LPARAM((at.y as isize) << 16 | (at.x as isize & 0xffff))
}

/// What Windows is told is there.
fn under(desk: &Desk, window: HWND, from_right: f64, from_top: f64) -> u32 {
    let (width, _) = desk.shape();
    desk.tell(&format!("move {} {from_top}", width - from_right));
    let at = spot(desk, window, from_right, from_top);
    // SAFETY: a plain question to a window of our own.
    unsafe { SendMessageW(window, WM_NCHITTEST, Some(WPARAM(0)), Some(at)) }.0 as u32
}

const BUTTONS: [(f64, u32, &str); 3] =
    [(17., HTCLOSE, "close"), (51., HTMAXBUTTON, "maximize"), (85., HTMINBUTTON, "minimize")];

fn all_there(desk: &Desk, window: HWND, place: &str) {
    for (from_right, wanted, name) in BUTTONS {
        for from_top in [3., 17., 30.] {
            // The real pointer may pass over the window just then.
            let found = (0..10).any(|_| under(desk, window, from_right, from_top) == wanted);
            assert!(found, "{place}: {from_top} down, that is not the button to {name}");
        }
    }
}

fn click(desk: &Desk, window: HWND, (from_right, hit, _): (f64, u32, &str)) {
    assert!((0..10).any(|_| under(desk, window, from_right, 17.) == hit));
    let at = spot(desk, window, from_right, 17.);
    for message in [WM_NCLBUTTONDOWN, WM_NCLBUTTONUP] {
        // SAFETY: as above.
        unsafe { PostMessageW(Some(window), message, WPARAM(hit as usize), at) }.unwrap();
    }
}

#[test]
#[ignore = "opens a window on this desktop"]
fn the_buttons_of_the_window_work() {
    let ada = Desk::open("buttons", "ada", SIZE, &[]);
    let window = ada.window("Earlybird");
    all_there(&ada, window, "when it is new");
    ada.go_by("Ada");
    all_there(&ada, window, "at home");
    let held = (0..10).any(|_| under(&ada, window, 200., 12.) == HTCAPTION);
    assert!(held, "the window cannot be moved by its top");
    ada.key("ctrl-,");
    until("there are settings", || ada.shows("While you are away"));
    all_there(&ada, window, "in the settings");
    pause(300);
    ada.key("ctrl-k");
    pause(500);
    ada.picture("dialog");
    all_there(&ada, window, "beside a dialog");
    ada.key("escape");
    pause(300);

    let [close, maximize, minimize] = BUTTONS;
    click(&ada, window, maximize);
    until("it is large", || unsafe { IsZoomed(window) }.as_bool());
    pause(500);
    all_there(&ada, window, "while it is large");
    click(&ada, window, maximize);
    until("it is as it was", || !unsafe { IsZoomed(window) }.as_bool());
    pause(500);
    click(&ada, window, minimize);
    until("it is out of the way", || unsafe { IsIconic(window) }.as_bool());
    unsafe {
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
    }
    until("it is back", || !unsafe { IsIconic(window) }.as_bool());
    pause(500);
    click(&ada, window, close);
    until("it is closed", || ada.ended());
}
