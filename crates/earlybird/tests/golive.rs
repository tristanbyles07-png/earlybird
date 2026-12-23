//! Going live, on screen: choosing between the test pattern and two windows of this test's own. Nothing else is looked
//! at. Run it with
//!
//! `cargo test -p earlybird --features driver --test golive -- --ignored --nocapture`

mod desk;

use std::thread::JoinHandle;

use desk::{Desk, alike, pause, until};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetClientRect, GetMessageW,
    GetWindowLongPtrW, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, SetWindowLongPtrW,
    ShowWindow, WM_APP, WM_CLOSE, WM_DESTROY, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE, WS_POPUP,
};
use windows::core::{HSTRING, w};

const GREEN: [u8; 3] = [31, 111, 74];
const ORANGE: [u8; 3] = [230, 120, 20];
const BLUE: [u8; 3] = [40, 70, 160];
/// Takes a new colour for the window.
const PAINT: u32 = WM_APP + 1;

/// A plain window of one colour, which can be given another.
struct Plain {
    window: isize,
    title: &'static str,
    thread: Option<JoinHandle<()>>,
}

fn colour(rgb: [u8; 3]) -> isize {
    isize::from(rgb[0]) | isize::from(rgb[1]) << 8 | isize::from(rgb[2]) << 16
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            PAINT => {
                SetWindowLongPtrW(window, GWLP_USERDATA, l.0);
                let _ = InvalidateRect(Some(window), None, false);
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let mut area = RECT::default();
                let context = BeginPaint(window, &mut paint);
                let _ = GetClientRect(window, &mut area);
                let brush = CreateSolidBrush(COLORREF(GetWindowLongPtrW(window, GWLP_USERDATA) as u32));
                FillRect(context, &area, brush);
                let _ = DeleteObject(brush.into());
                let _ = EndPaint(window, &paint);
            }
            WM_CLOSE => {
                let _ = DestroyWindow(window);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    LRESULT(0)
}

impl Plain {
    fn open(title: &'static str, left: i32, size: (i32, i32), first: [u8; 3]) -> Self {
        let (send, receive) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            let class = w!("EarlybirdPlainTestWindow");
            // Refused the second time, as it is there already.
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(handle), lpszClassName: class, ..Default::default() });
            let name = HSTRING::from(title);
            let (style, more) = (WS_POPUP, WS_EX_NOACTIVATE);
            let window =
                CreateWindowExW(more, class, &name, style, left, 40, size.0, size.1, None, None, None, None).unwrap();
            SetWindowLongPtrW(window, GWLP_USERDATA, colour(first));
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            send.send(window.0 as isize).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
        });
        Self { window: receive.recv().unwrap(), title, thread: Some(thread) }
    }

    fn post(&self, message: u32, value: isize) {
        let window = HWND(self.window as *mut _);
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(value)) };
    }

    fn paint(&self, rgb: [u8; 3]) {
        self.post(PAINT, colour(rgb));
    }
}

impl Drop for Plain {
    fn drop(&mut self) {
        self.post(WM_CLOSE, 0);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Whether the preview shows this colour in its middle.
fn previews(desk: &Desk, name: &str, wanted: [u8; 3]) -> bool {
    let Some(preview) = desk.part("preview") else { return false };
    alike(desk.picture(name).at(&preview, 0.5, 0.5), wanted)
}

#[test]
#[ignore = "opens two copies of the app and two windows of its own on the desktop"]
fn going_live_shows_what_will_be_shared() {
    let game = Plain::open("Test game", 40, (640, 360), GREEN);
    let notes = Plain::open("Test notes, with a name that goes on for longer than fits", 700, (300, 420), BLUE);
    let windows = format!("{}:{};{}:{}", game.window, game.title, notes.window, notes.title);
    let mut ada = Desk::open("golive", "ada", (1200, 780), &[("EARLYBIRD_TEST_WINDOWS", windows)]);
    let bo = Desk::open("golive", "bo", (1200, 780), &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    for desk in [&ada, &bo] {
        desk.click("Voice channel Lounge");
        until("in the call", || desk.shows("Voice connected: Lounge · Friends"));
    }

    ada.click("Share screen (Ctrl+Shift+S)");
    until("there is a preview at once", || ada.part("preview").is_some());
    let choices = ["720p", "1080p", "1440p", "30 fps", "60 fps", game.title, notes.title];
    until("everything can be chosen", || choices.iter().all(|label| ada.shows(label)));
    pause(700);
    ada.picture("test-pattern");

    ada.click(game.title);
    until("the game is previewed", || previews(&ada, "game", GREEN));
    game.paint(ORANGE);
    until("the preview follows it", || previews(&ada, "game-later", ORANGE));
    ada.click(notes.title);
    until("the notes are previewed", || previews(&ada, "notes", BLUE));
    // They are taller than wide, so there is room beside them.
    let beside = ada.picture("notes-whole").at(&ada.part("preview").unwrap(), 0.05, 0.5);
    assert!(!alike(beside, BLUE), "the preview cuts off a tall window");
    ada.resize((900, 560));
    pause(300);
    ada.picture("small-window");
    assert!(ada.part("go-live").is_some_and(|button| button.top + button.height < 560.), "the button is out of sight");
    ada.resize((1200, 780));
    drop(notes);
    until("a window that closes is no longer shown", || ada.part("preview").is_none());
    ada.picture("closed");

    ada.click("Test pattern");
    ada.click("720p");
    ada.click("30 fps");
    until("back to the pattern", || ada.part("preview").is_some());
    ada.click("Go live");
    until("Ada is live", || ada.shows("Sharing Test pattern, nobody watching"));
    bo.click("Watch Ada's screen");
    until("Bo watches", || ada.shows("Sharing Test pattern, 1 watching"));
    pause(1500);
    ada.picture("live");
    ada.key("ctrl-shift-s");
    until("Ada has stopped", || ada.shows("Share screen (Ctrl+Shift+S)"));

    // Opened and closed again and again, as someone who cannot choose would.
    for _ in 0..8 {
        ada.key("ctrl-shift-s");
        pause(250);
        ada.key("escape");
        pause(350);
    }
    assert!(!ada.shows("Go live"), "it stays open");
    ada.key("ctrl-shift-s");
    until("it opens once more", || ada.shows("Go live"));
    pause(700);
    ada.picture("remembered");
    ada.key("enter");
    until("Enter goes live too", || ada.shows("Sharing Test pattern, nobody watching"));
}
