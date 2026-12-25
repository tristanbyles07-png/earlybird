//! The crow by the clock, so that Earlybird goes on when its window is closed. A window that nobody sees belongs to it. It
//! is also how a second copy, started by a click on the icon, finds the one that runs and has it come forward.

use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use async_channel::Sender;
use earlybird_core::Node;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::*;
use gpui_kit::*;
use image::imageops::FilterType;
use image::{ImageFormat, Rgba};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowThreadProcessId, HICON, LR_DEFAULTCOLOR, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SW_HIDE, SW_SHOW, SetForegroundWindow, ShowWindow,
    ShowWindowAsync, TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_COMMAND,
    WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::app::Earlybird;
use crate::dialogs;
use crate::install::{self, Places};
use crate::notices::{self, Target};
use crate::theme::palette;

const CLASS: PCWSTR = w!("EarlybirdBackground");
/// From another copy: come forward.
const COME: u32 = WM_APP;
/// From the icon, with what the mouse did.
const MOUSE: u32 = WM_APP + 1;
/// The icon is to look different.
const LOOK: u32 = WM_APP + 2;
/// In tests: the newest notification is clicked.
#[cfg(feature = "driver")]
const CLICK: u32 = WM_APP + 3;

/// What can be chosen from the icon.
const OPEN: u32 = 1;
const QUIT: u32 = 2;

/// The setting for what closing the window does.
const STAYS: &str = "window/stays";
/// Whether they have been told that it goes on.
const TOLD: &str = "window/told";

/// What someone wants of the window, from outside of it.
pub enum Asked {
    Open,
    Quit,
    /// They clicked a notification.
    Go(Target),
}

/// What the icon shows.
#[derive(Clone, PartialEq)]
struct Look {
    shown: bool,
    /// How much there is to read.
    new: usize,
}

impl Look {
    fn words(&self) -> String {
        match self.new {
            0 => "Earlybird".to_owned(),
            new => format!("Earlybird: {new} new"),
        }
    }
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static ASKED: OnceLock<Sender<Asked>> = OnceLock::new();
static SHOWN: Mutex<Look> = Mutex::new(Look { shown: false, new: 0 });

fn window() -> Option<HWND> {
    let window = WINDOW.load(Ordering::Acquire);
    (window != 0).then_some(HWND(window as *mut _))
}

fn ask(asked: Asked) {
    if let Some(sender) = ASKED.get() {
        let _ = sender.try_send(asked);
    }
}

/// How a copy is found: by the folder it keeps its things in.
fn name_for(data: &Path) -> HSTRING {
    HSTRING::from(std::fs::canonicalize(data).unwrap_or_else(|_| data.to_owned()).as_path())
}

/// Whether a copy uses this folder.
pub fn runs(data: &Path) -> bool {
    // Opening it does not empty it, and there may be no data at all.
    std::fs::File::open(data.join("lock")).is_ok_and(|lock| lock.try_lock().is_err())
}

/// Has the copy that uses this folder come forward, if there is one. Waits a little for one that is only just opening,
/// or closing.
pub fn wake(data: &Path) -> bool {
    tell_other(data, COME, 0)
}

/// Has the copy that uses this folder quit. Says whether it did.
pub fn end_other(data: &Path) -> bool {
    tell_other(data, WM_COMMAND, QUIT as usize);
    (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        !runs(data)
    })
}

fn tell_other(data: &Path, message: u32, word: usize) -> bool {
    for _ in 0..80 {
        if !runs(data) {
            return false;
        }
        // SAFETY: plain calls, with texts that outlive them.
        unsafe {
            if let Ok(there) = FindWindowW(CLASS, &name_for(data)) {
                let mut process = 0;
                GetWindowThreadProcessId(there, Some(&mut process));
                // We were just clicked, so we may come forward. This hands that on.
                let _ = AllowSetForegroundWindow(process);
                return PostMessageW(Some(there), message, WPARAM(word), LPARAM(0)).is_ok();
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// The crow, with a red dot if there is something to read.
fn icon(dot: bool) -> Option<HICON> {
    // SAFETY: a plain call.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    let crow = image::load_from_memory(include_bytes!("../assets/crow-small.png")).ok()?;
    let mut crow = crow.resize_exact(size, size, FilterType::Lanczos3).to_rgba8();
    if dot {
        let radius = size as f32 * 0.24;
        let middle = size as f32 - radius;
        for (x, y, pixel) in crow.enumerate_pixels_mut() {
            let away = (x as f32 + 0.5 - middle).hypot(y as f32 + 0.5 - middle);
            if away < radius {
                *pixel = Rgba([237, 66, 69, 255]);
            } else if away < radius + 1. {
                pixel.0[3] = 0;
            }
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    crow.write_to(&mut png, ImageFormat::Png).ok()?;
    // SAFETY: Windows copies what it needs out of the picture. The number is the version of icons it knows.
    unsafe { CreateIconFromResourceEx(png.get_ref(), true, 0x0003_0000, size as i32, size as i32, LR_DEFAULTCOLOR) }
        .ok()
}

/// Makes the icon by the clock look as `SHOWN` says. `anew` after Windows' taskbar was started again.
fn draw(window: HWND, anew: bool) {
    static THERE: Mutex<bool> = Mutex::new(false);
    let look = SHOWN.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let mut there = THERE.lock().unwrap_or_else(PoisonError::into_inner);
    *there &= !anew;
    // Tests leave the desktop as it is, and say it instead.
    if cfg!(feature = "driver") {
        let words = look.words();
        eprintln!("tray: {}", if look.shown { &words } else { "nothing" });
        return;
    }
    let mut data = about(window);
    // SAFETY: `data` is as large as it says, and the icon goes only once Windows has its own copy.
    unsafe {
        if !look.shown {
            if std::mem::take(&mut *there) {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            }
            return;
        }
        let picture = icon(look.new > 0);
        data.uFlags = NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = MOUSE;
        if let Some(picture) = picture {
            data.uFlags |= NIF_ICON;
            data.hIcon = picture;
        }
        // One place less than there is, for the zero at the end.
        let room = data.szTip.len() - 1;
        data.szTip.iter_mut().zip(look.words().encode_utf16().take(room)).for_each(|(to, from)| *to = from);
        *there = Shell_NotifyIconW(if *there { NIM_MODIFY } else { NIM_ADD }, &data).as_bool();
        if let Some(picture) = picture {
            let _ = DestroyIcon(picture);
        }
    }
}

fn about(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() }
}

/// Takes the icon away, which Windows would otherwise leave until the mouse passes over it. From here on a copy that is
/// started waits for this one to end, instead of asking it to come forward.
fn leave() {
    if let Some(window) = window() {
        // SAFETY: plain calls.
        unsafe {
            if !cfg!(feature = "driver") {
                let _ = Shell_NotifyIconW(NIM_DELETE, &about(window));
            }
            let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn choose(choice: u32) {
    match choice {
        OPEN => ask(Asked::Open),
        QUIT => ask(Asked::Quit),
        _ => {}
    }
}

/// What a right click on the icon opens.
fn menu(window: HWND) {
    // SAFETY: plain calls. The menu goes once something was chosen.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, OPEN as usize, w!("Open Earlybird"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, QUIT as usize, w!("Quit Earlybird"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without these two, a click elsewhere does not close it.
        let _ = SetForegroundWindow(window);
        let choice = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, at.x, at.y, None, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        choose(choice.0 as u32);
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    static TASKBAR: OnceLock<u32> = OnceLock::new();
    // SAFETY: plain calls.
    let taskbar = *TASKBAR.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    match message {
        COME => ask(Asked::Open),
        MOUSE if l.0 as u32 == WM_LBUTTONUP => ask(Asked::Open),
        MOUSE if l.0 as u32 == WM_RBUTTONUP => menu(window),
        LOOK => draw(window, false),
        WM_COMMAND => choose(w.0 as u32),
        WM_DESTROY => {
            WINDOW.store(0, Ordering::Release);
            // SAFETY: a plain call.
            unsafe { PostQuitMessage(0) }
        }
        #[cfg(feature = "driver")]
        CLICK => notices::click_newest(),
        _ if message == taskbar => draw(window, true),
        // SAFETY: what this was called with.
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

/// Makes the window behind the icon, in a thread of its own: a menu that is open holds up its thread.
fn start(data: &Path, asked: Sender<Asked>) {
    if ASKED.set(asked).is_err() {
        return;
    }
    let name = name_for(data);
    let run = move || {
        // SAFETY: plain calls, with texts that outlive them.
        unsafe {
            let Ok(program) = GetModuleHandleW(None) else { return };
            let class = WNDCLASSW {
                lpfnWndProc: Some(hear),
                hInstance: program.into(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassW(&class);
            let made = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS,
                &name,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(program.into()),
                None,
            );
            let Ok(window) = made else { return };
            WINDOW.store(window.0 as isize, Ordering::Release);
            draw(window, false);
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                DispatchMessageW(&message);
            }
        }
    };
    let _ = std::thread::Builder::new().name("earlybird-tray".into()).spawn(run);
}

fn native(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Whether Earlybird goes on when its window is closed. In tests, only once that is chosen.
pub fn stays(node: &Node) -> bool {
    match node.setting(STAYS).as_deref() {
        Some(chosen) => chosen == "on",
        None => !cfg!(feature = "driver"),
    }
}

impl Earlybird {
    pub fn choose_stays(&mut self, stays: bool, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.client.node().set_setting(STAYS, if stays { "on" } else { "off" });
        self.report(saved, window, cx);
    }

    /// Puts the crow by the clock, and does what is asked there. For the main window.
    pub fn settle_by_the_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (sender, asked) = async_channel::unbounded();
        start(&self.data_dir, sender.clone());
        notices::start(&self.data_dir, sender);
        self.subscriptions.push(cx.on_app_quit(|_, _| {
            leave();
            notices::clear();
            async {}
        }));
        let app = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            app.update(cx, |app, cx| app.may_close(window, cx)).unwrap_or(true)
        });
        self.outside_asks = cx.spawn_in(window, async move |this, cx| {
            while let Ok(asked) = asked.recv().await {
                let done = this.update_in(cx, |this, window, cx| match asked {
                    Asked::Open => this.come_forward(window, cx),
                    Asked::Quit => this.quit(window, cx),
                    Asked::Go(target) => {
                        this.come_forward(window, cx);
                        this.follow(target, window, cx);
                    }
                });
                if done.is_err() {
                    break;
                }
            }
        });
    }

    /// Ends the program because someone asked for that.
    pub fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_end(window, cx) {
            cx.quit();
        }
    }

    /// Whether nobody is left with half a file if we end now. If someone is, it asks.
    fn may_end(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.client.is_handing_out() {
            return true;
        }
        self.come_forward(window, cx);
        // Asking to quit twice asks once.
        window.close_all_dialogs(cx);
        dialogs::confirm(
            "A file is still on its way",
            "Something you shared is not with your friends yet, nor in the mailbox for them. If you quit now, it goes on \
             when you open Earlybird again.",
            "Quit anyway",
            |_, _, cx| cx.quit(),
            window,
            cx,
        );
        false
    }

    /// Has the icon show how much there is to read or answer.
    pub fn tell_tray(&self, new: usize) {
        let look = Look { shown: stays(&self.client.node()), new };
        let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if *shown != look {
            *shown = look;
            // Before there is a window, it looks for itself once there is.
            if let Some(window) = window() {
                // SAFETY: a plain call.
                let _ = unsafe { PostMessageW(Some(window), LOOK, WPARAM(0), LPARAM(0)) };
            }
        }
    }

    /// The window is to be closed. If Earlybird goes on without it, it is only hidden.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (goes_on, told) = {
            let node = self.client.node();
            // Someone who has not even said their name has nothing to wait for.
            (node.display_name().is_some() && stays(&node), node.setting(TOLD).is_some())
        };
        if !goes_on {
            return self.may_end(window, cx);
        }
        if told {
            self.hide(window, cx)
        } else {
            self.explain(window, cx)
        }
        false
    }

    /// Goes on without a window. As with closing, that ends the call: nobody is to be heard without knowing.
    fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(native) = native(window) else { return };
        window.close_all_dialogs(cx);
        self.keep_half_written(cx);
        if self.call.is_some() {
            self.leave_voice(window, cx);
        }
        // It listens to the microphone too.
        self.stop_sound_check(cx);
        let others = self.outside.drain(..).map(|outside| outside.window).chain(self.small_call.take());
        for other in others.collect::<Vec<_>>() {
            cx.defer(move |cx| {
                let _ = other.update(cx, |_, window, _| window.remove_window());
            });
        }
        self.hidden = true;
        // SAFETY: a plain call. It does not wait, as hiding a window has things to say to it.
        let _ = unsafe { ShowWindowAsync(native, SW_HIDE) };
    }

    /// Shows the window in front of the others, from wherever it is.
    pub fn come_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.hidden) {
            return window.activate_window();
        }
        let Some(native) = native(window).map(|window| window.0 as isize) else { return };
        cx.spawn_in(window, async move |this, cx| {
            // Not while the app is busy with something: showing a window has things to say to it.
            // SAFETY: a plain call.
            let _ = unsafe { ShowWindow(HWND(native as *mut _), SW_SHOW) };
            let _ = this.update_in(cx, |this, window, cx| {
                window.activate_window();
                this.refresh(window, cx);
            });
        })
        .detach();
    }

    /// Said once, the first time the window is closed.
    fn explain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.client.node().set_setting(TOLD, "yes");
        let (app, places) = (cx.entity(), install::installed_here());
        let explained = cx.new(|_| Explained { app, places });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.title("Earlybird keeps running").w(px(460.)).child(explained.clone())
        });
    }
}

struct Explained {
    app: Entity<Earlybird>,
    /// Where it is installed, if this is that copy.
    places: Option<Places>,
}

impl Render for Explained {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let about = "Closing the window leaves it by the clock, as a small crow, so messages and files still reach you. \
                     Windows may put the crow behind the little arrow there. Click it to open the window again, or \
                     right-click it to quit.";
        let with_windows = self.places.clone().map(|places| {
            let label = "Start with Windows";
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    Switch::new("start-with-windows")
                        .checked(places.starts_with_windows())
                        .accessibility_label(label)
                        .on_click(cx.listener(move |this, on: &bool, window, cx| {
                            let done = places.start_with_windows(*on);
                            this.app.update(cx, |app, cx| app.report(done, window, cx));
                            cx.notify();
                        })),
                )
                .child(label)
        });
        let quit =
            Button::new("quit-instead").ghost().label("Quit instead").on_click(cx.listener(|this, _, window, cx| {
                this.app.update(cx, |app, cx| {
                    app.choose_stays(false, window, cx);
                    app.quit(window, cx);
                });
            }));
        let keep = Button::new("keep-running")
            .primary()
            .label("Keep running")
            .on_click(cx.listener(|this, _, window, cx| this.app.update(cx, |app, cx| app.hide(window, cx))));
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_color(p.secondary).child(about))
            .children(with_windows)
            .child(div().text_color(p.muted).child("You can change this in Settings, under While you are away."))
            // The first of them has the keyboard, and that is not to be the one that quits.
            .child(div().flex().flex_row_reverse().gap_2().child(keep).child(quit))
    }
}

#[cfg(test)]
mod tests {
    use super::{DestroyIcon, Look, icon};

    #[test]
    fn the_icon_says_what_is_new() {
        let look = |new| Look { shown: true, new }.words();
        assert_eq!((look(0), look(12)), ("Earlybird".to_owned(), "Earlybird: 12 new".to_owned()));
    }

    #[test]
    #[ignore = "shows an icon by the clock of this desktop"]
    #[cfg(not(feature = "driver"))]
    fn the_crow_comes_and_goes() {
        use windows::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};

        use super::{
            Asked, Duration, LOOK, LPARAM, MOUSE, PostMessageW, SHOWN, WM_LBUTTONUP, WPARAM, leave, start, window,
        };
        let becomes = |wanted: bool| {
            let found = (0..50).any(|_| {
                std::thread::sleep(Duration::from_millis(100));
                let Some(window) = window() else { return !wanted };
                let about = NOTIFYICONIDENTIFIER {
                    cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                    hWnd: window,
                    uID: 1,
                    ..Default::default()
                };
                unsafe { Shell_NotifyIconGetRect(&about) }.is_ok() == wanted
            });
            assert!(found, "there is an icon: {}", !wanted);
        };
        let folder = tempfile::tempdir().unwrap();
        *SHOWN.lock().unwrap() = Look { shown: true, new: 3 };
        let (sender, asked) = async_channel::unbounded();
        start(folder.path(), sender);
        becomes(true);
        // What a click on it says.
        unsafe { PostMessageW(window(), MOUSE, WPARAM(0), LPARAM(WM_LBUTTONUP as isize)) }.unwrap();
        assert!(matches!(asked.recv_blocking(), Ok(Asked::Open)));
        *SHOWN.lock().unwrap() = Look { shown: false, new: 0 };
        unsafe { PostMessageW(window(), LOOK, WPARAM(0), LPARAM(0)) }.unwrap();
        becomes(false);
        leave();
    }

    #[test]
    fn windows_takes_both_icons() {
        for dot in [false, true] {
            let made = icon(dot).expect("an icon");
            unsafe { DestroyIcon(made) }.unwrap();
        }
    }
}
