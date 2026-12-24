//! The watching side: a window of its own that decodes a stream and draws it with the graphics card. Its title shows
//! what is arriving; double-click or F11 fills the screen.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use earlybird_core::priority::ahead_of_others;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, GetMonitorInfoW, GetStockObject, HBRUSH, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_F11};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Interface, PCWSTR, w};

use crate::d3d::{Colour, Converter, Gpu};
use crate::decoder::{Decoder, Picture};
use crate::mf::Media;
use crate::playout::Playout;
use crate::{VideoFrame, sharpness};

const CLASS: PCWSTR = w!("EarlybirdViewer");
/// How often to look for new pictures, and for what the person does with the window.
const LOOK: Duration = Duration::from_millis(2);

/// What is arriving, measured over the last second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewerStats {
    /// Zero until the first picture.
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Bits per second.
    pub bitrate: u64,
}

struct Shared {
    /// Asks for a key frame.
    lost: Box<dyn Fn() + Send + Sync>,
    stop: AtomicBool,
    closed: AtomicBool,
    window: AtomicIsize,
    stats: Mutex<ViewerStats>,
    problem: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The window stays open until this is dropped or the person closes it.
pub struct Viewer {
    shared: Arc<Shared>,
}

impl Viewer {
    /// With `focus`, the new window takes the keyboard, as a window someone asked for should. `lost` is called when a
    /// picture was damaged, so that only a key frame helps.
    pub fn open(
        title: String,
        frames: async_channel::Receiver<Arc<VideoFrame>>,
        focus: bool,
        lost: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            lost: Box::new(lost),
            stop: AtomicBool::default(),
            closed: AtomicBool::default(),
            window: AtomicIsize::default(),
            stats: Mutex::default(),
            problem: Mutex::default(),
        });
        let (ready, started) = channel();
        let thread_shared = shared.clone();
        std::thread::Builder::new()
            .name("earlybird-viewer".into())
            .spawn(move || run(&title, focus, &frames, &thread_shared, &ready))?;
        started.recv().map_err(|_| anyhow!("the viewer stopped before it opened"))??;
        Ok(Self { shared })
    }

    /// True once the person has closed the window, or it failed.
    pub fn closed(&self) -> bool {
        self.shared.closed.load(Ordering::Relaxed)
    }

    pub fn problem(&self) -> Option<String> {
        lock(&self.shared.problem).clone()
    }

    pub fn stats(&self) -> ViewerStats {
        *lock(&self.shared.stats)
    }

    #[cfg(test)]
    pub(crate) fn window(&self) -> isize {
        self.shared.window.load(Ordering::Relaxed)
    }
}

impl Drop for Viewer {
    /// Closes the window. Its thread ends by itself, so a window being dragged never holds up the app.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn run(
    title: &str,
    focus: bool,
    frames: &async_channel::Receiver<Arc<VideoFrame>>,
    shared: &Shared,
    ready: &Sender<Result<()>>,
) {
    ahead_of_others();
    // COM must outlive everything made with it, so it is declared first.
    let _media;
    let gpu;
    let mut decoder;
    let mut window;
    let mut screen;
    match (|| -> Result<_> {
        let media = Media::start()?;
        let gpu = Gpu::new()?;
        let decoder = Decoder::new(&gpu)?;
        let window = Window::open(&format!("{title} · waiting for the picture…"), focus)?;
        let screen = Screen::new(&gpu, window.handle)?;
        Ok((media, gpu, decoder, window, screen))
    })() {
        Ok(started) => {
            (_media, gpu, decoder, window, screen) = started;
            shared.window.store(window.handle.0 as isize, Ordering::Relaxed);
            let _ = ready.send(Ok(()));
        }
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    }
    if let Err(error) = watch(&gpu, &mut decoder, &mut window, &mut screen, title, frames, shared) {
        *lock(&shared.problem) = Some(format!("The stream could not be shown: {error:#}"));
    }
    shared.closed.store(true, Ordering::Relaxed);
}

fn watch(
    gpu: &Gpu,
    decoder: &mut Decoder,
    window: &mut Window,
    screen: &mut Screen,
    title: &str,
    frames: &async_channel::Receiver<Arc<VideoFrame>>,
    shared: &Shared,
) -> Result<()> {
    let mut playout = Playout::new(Instant::now());
    // Pictures that are here, and when to show each.
    let mut here = VecDeque::new();
    // Decoding can only start at a key frame.
    let mut waiting_for_key = true;
    let mut measured = (Instant::now(), 0u32, 0u64);
    let mut failures = 0;
    while !shared.stop.load(Ordering::Relaxed) {
        let events = window.pump();
        if events.close {
            break;
        }
        if events.fill_screen {
            window.toggle_fullscreen();
        }
        if events.leave_screen {
            window.leave_fullscreen();
        }
        while let Ok(frame) = frames.try_recv() {
            here.push_back((playout.show_at(frame.time_us, Instant::now()), frame));
        }
        let mut fresh = false;
        let now = Instant::now();
        while let Some((_, frame)) = here.pop_front_if(|(show, _)| *show <= now) {
            measured.2 += frame.data.len() as u64;
            if waiting_for_key && !frame.key {
                continue;
            }
            waiting_for_key = false;
            match decoder.decode(gpu, &frame.data, frame.time_us) {
                Ok(true) => {
                    fresh = true;
                    measured.1 += 1;
                    failures = 0;
                }
                Ok(false) => {}
                // A damaged picture: ask for a key frame, and give up if that keeps failing.
                Err(error) => {
                    waiting_for_key = true;
                    failures += 1;
                    if failures > 5 {
                        return Err(error);
                    }
                    (shared.lost)();
                }
            }
        }
        if fresh || events.repaint {
            screen.draw(gpu, decoder.picture())?;
        }
        let elapsed = measured.0.elapsed();
        if elapsed >= Duration::from_secs(1) {
            let stats = match decoder.picture() {
                Some(picture) => {
                    let (width, height) = picture.size();
                    ViewerStats {
                        width,
                        height,
                        fps: (f64::from(measured.1) / elapsed.as_secs_f64()).round() as u32,
                        bitrate: (measured.2 as f64 * 8.0 / elapsed.as_secs_f64()) as u64,
                    }
                }
                None => ViewerStats::default(),
            };
            *lock(&shared.stats) = stats;
            if stats.width > 0 {
                let rate = crate::rate_text(stats.bitrate);
                window.set_title(&format!(
                    "{title} · {} · {} fps · {rate}",
                    sharpness((stats.width, stats.height)),
                    stats.fps
                ));
            }
            measured = (Instant::now(), 0, 0);
        }
        if !fresh {
            let next = here.front().map_or(LOOK, |(show, _)| show.saturating_duration_since(Instant::now()));
            std::thread::sleep(next.min(LOOK));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Events {
    close: bool,
    repaint: bool,
    fill_screen: bool,
    leave_screen: bool,
}

thread_local! {
    /// What the window procedure saw, for the viewer's loop on the same thread.
    static EVENTS: Cell<Events> = Cell::new(Events::default());
}

fn note(change: impl FnOnce(&mut Events)) {
    EVENTS.with(|cell| {
        let mut events = cell.get();
        change(&mut events);
        cell.set(events);
    });
}

unsafe extern "system" fn handle(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_CLOSE => {
            note(|events| events.close = true);
            return LRESULT(0);
        }
        WM_SIZE | WM_PAINT => note(|events| events.repaint = true),
        WM_LBUTTONDBLCLK => note(|events| events.fill_screen = true),
        WM_KEYDOWN if wparam.0 == VK_F11.0 as usize => note(|events| events.fill_screen = true),
        WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => note(|events| events.leave_screen = true),
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

struct Window {
    handle: HWND,
    /// Where the window was before it filled the screen.
    before: Option<WINDOWPLACEMENT>,
}

impl Window {
    fn open(title: &str, focus: bool) -> Result<Self> {
        static REGISTER: Once = Once::new();
        unsafe {
            // Draw in real pixels, not stretched by display scaling.
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            REGISTER.call_once(|| {
                let class = WNDCLASSW {
                    style: CS_DBLCLKS,
                    lpfnWndProc: Some(handle),
                    hInstance: instance,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                    lpszClassName: CLASS,
                    ..Default::default()
                };
                RegisterClassW(&class);
            });
            let title = wide(title);
            let handle = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                None,
                None,
                Some(instance),
                None,
            )
            .context("Windows would not open the viewer window")?;
            let dark = BOOL(1);
            let _ = DwmSetWindowAttribute(handle, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let monitor = MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST);
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                // A 16:9 window two thirds of the screen wide, in the middle.
                let area = info.rcWork;
                let width = (area.right - area.left) * 2 / 3;
                let height = width * 9 / 16;
                let mut outer = RECT { left: 0, top: 0, right: width, bottom: height };
                let _ = AdjustWindowRectEx(&mut outer, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE::default());
                let (width, height) = (outer.right - outer.left, outer.bottom - outer.top);
                let left = area.left + (area.right - area.left - width) / 2;
                let top = area.top + (area.bottom - area.top - height) / 2;
                let _ = SetWindowPos(handle, None, left, top, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let _ = ShowWindow(handle, if focus { SW_SHOWNORMAL } else { SW_SHOWNOACTIVATE });
            Ok(Self { handle, before: None })
        }
    }

    fn pump(&self) -> Events {
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        EVENTS.take()
    }

    fn set_title(&self, title: &str) {
        let title = wide(title);
        unsafe {
            let _ = SetWindowTextW(self.handle, PCWSTR(title.as_ptr()));
        }
    }

    fn toggle_fullscreen(&mut self) {
        if self.before.is_some() {
            self.leave_fullscreen();
            return;
        }
        unsafe {
            let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let monitor = MonitorFromWindow(self.handle, MONITOR_DEFAULTTONEAREST);
            if GetWindowPlacement(self.handle, &mut placement).is_err()
                || !GetMonitorInfoW(monitor, &mut info).as_bool()
            {
                return;
            }
            SetWindowLongPtrW(self.handle, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
            let area = info.rcMonitor;
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let _ = SetWindowPos(self.handle, Some(HWND_TOP), area.left, area.top, width, height, SWP_FRAMECHANGED);
            self.before = Some(placement);
        }
    }

    fn leave_fullscreen(&mut self) {
        let Some(placement) = self.before.take() else { return };
        unsafe {
            SetWindowLongPtrW(self.handle, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize);
            let _ = SetWindowPlacement(self.handle, &placement);
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED;
            let _ = SetWindowPos(self.handle, None, 0, 0, 0, 0, flags);
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.handle);
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The window's picture on the graphics card.
struct Screen {
    chain: IDXGISwapChain1,
    window: HWND,
    size: (u32, u32),
    /// The converter and the picture size it was made for.
    converter: Option<(Converter, (u32, u32))>,
}

impl Screen {
    fn new(gpu: &Gpu, window: HWND) -> Result<Self> {
        let description = DXGI_SWAP_CHAIN_DESC1 {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        let chain = unsafe {
            let device: IDXGIDevice = gpu.device.cast()?;
            let factory: IDXGIFactory2 = device.GetAdapter()?.GetParent()?;
            let chain = factory.CreateSwapChainForHwnd(&gpu.device, window, &description, None, None)?;
            factory.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER)?;
            chain
        };
        Ok(Self { chain, window, size: (0, 0), converter: None })
    }

    fn draw(&mut self, gpu: &Gpu, picture: Option<Picture<'_>>) -> Result<()> {
        let mut client = RECT::default();
        unsafe { GetClientRect(self.window, &mut client)? };
        let size = (client.right.max(0) as u32, client.bottom.max(0) as u32);
        let Some(picture) = picture else { return Ok(()) };
        if size.0 == 0 || size.1 == 0 {
            return Ok(()); // Minimised.
        }
        if size != self.size {
            self.converter = None;
            unsafe {
                self.chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            }
            self.size = size;
        }
        let mut description = D3D11_TEXTURE2D_DESC::default();
        unsafe { picture.texture.GetDesc(&mut description) };
        let stored = (description.Width, description.Height);
        if self.converter.as_ref().is_none_or(|(_, input)| *input != stored) {
            self.converter = Some((Converter::new(gpu, stored, Colour::Video, size, Colour::Rgb)?, stored));
        }
        let (converter, _) = self.converter.as_ref().context("no converter")?;
        unsafe {
            let back: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            converter.draw(gpu, picture.texture, 0, picture.visible, &back)?;
            self.chain.Present(0, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }
}
