//! What can be shared: each screen, and each open window of another program. Cameras are found elsewhere.

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, HDC, HMONITOR,
    MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow, GetWindowLongPtrW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, MONITORINFOF_PRIMARY, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PCWSTR};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Screen {
        handle: isize,
        number: usize,
        main: bool,
        width: u32,
        height: u32,
    },
    Window {
        handle: isize,
        title: String,
        minimized: bool,
    },
    /// The id is what Windows calls it.
    Camera {
        id: String,
        name: String,
    },
    /// A made-up screen, for tests and test builds.
    Pattern,
}

impl Source {
    pub fn name(&self) -> String {
        match self {
            Source::Screen { number, main: true, .. } => format!("Screen {number} (main)"),
            Source::Screen { number, .. } => format!("Screen {number}"),
            Source::Window { title, .. } => title.clone(),
            Source::Camera { name, .. } => name.clone(),
            Source::Pattern => "Test pattern".into(),
        }
    }
}

/// The screens (main one first), then other programs' windows, front-most first.
pub fn sources() -> Vec<Source> {
    let mut sources = screens();
    sources.extend(windows());
    sources
}

fn screens() -> Vec<Source> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
        // SAFETY: it is the list below, which Windows hands back and nothing else touches until it has gone through all.
        let found = unsafe { &mut *(found.0 as *mut Vec<HMONITOR>) };
        found.push(monitor);
        true.into()
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM((&raw mut monitors) as isize));
    }
    let mut screens: Vec<(bool, isize, u32, u32)> = monitors
        .into_iter()
        .filter_map(|monitor| {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) }.ok().ok()?;
            // The resolution in real pixels, whatever the display scaling.
            let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            unsafe { EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) }
                .ok()
                .ok()?;
            let main = info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0;
            Some((main, monitor.0 as isize, mode.dmPelsWidth, mode.dmPelsHeight))
        })
        .collect();
    screens.sort_by_key(|screen| !screen.0);
    screens
        .into_iter()
        .enumerate()
        .map(|(index, (main, handle, width, height))| Source::Screen { handle, number: index + 1, main, width, height })
        .collect()
}

fn windows() -> Vec<Source> {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: as for the screens.
        let found = unsafe { &mut *(found.0 as *mut Vec<Source>) };
        if let Some(source) = describe(window) {
            found.push(source);
        }
        true.into()
    }
    let mut found: Vec<Source> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM((&raw mut found) as isize));
    }
    found
}

/// The window as something to share, if it is one a person would recognise: visible, titled, and not ours.
fn describe(window: HWND) -> Option<Source> {
    unsafe {
        if !IsWindowVisible(window).as_bool() {
            return None;
        }
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        let owned = GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
        if style & WS_EX_TOOLWINDOW.0 != 0 || (owned && style & WS_EX_APPWINDOW.0 == 0) {
            return None;
        }
        // Hidden windows of store apps and other virtual desktops are "cloaked".
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
        if cloaked != 0 {
            return None;
        }
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        if process == GetCurrentProcessId() {
            return None;
        }
        let mut class = [0u16; 64];
        let length = GetClassNameW(window, &mut class) as usize;
        if String::from_utf16_lossy(&class[..length]) == "Progman" {
            return None;
        }
        let mut title = [0u16; 512];
        let length = GetWindowTextW(window, &mut title) as usize;
        let title = String::from_utf16_lossy(&title[..length]).trim().to_owned();
        if title.is_empty() {
            return None;
        }
        Some(Source::Window { handle: window.0 as isize, title, minimized: IsIconic(window).as_bool() })
    }
}

/// The program that draws a window. Store apps sit inside a frame that belongs to Windows, so look inside it.
pub(crate) fn program_of(handle: isize) -> u32 {
    struct Search {
        frame: u32,
        inside: u32,
    }
    unsafe extern "system" fn each(child: HWND, search: LPARAM) -> BOOL {
        // SAFETY: as for the screens.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(child, Some(&mut process)) };
        if process == search.frame {
            return true.into();
        }
        search.inside = process;
        false.into()
    }
    let window = HWND(handle as *mut _);
    let mut search = Search { frame: 0, inside: 0 };
    let mut class = [0u16; 64];
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut search.frame));
        let length = GetClassNameW(window, &mut class) as usize;
        if String::from_utf16_lossy(&class[..length]) == "ApplicationFrameWindow" {
            let _ = EnumChildWindows(Some(window), Some(each), LPARAM((&raw mut search) as isize));
        }
    }
    if search.inside != 0 { search.inside } else { search.frame }
}
