//! The watching side: decodes a stream and draws it with the graphics card, for the app's window or in one of its own.
//! The title of that one shows what is arriving; double-click or F11 fills the screen.

use std::any::Any;
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use earlybird_core::priority::ahead_of_others;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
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
use windows::core::{BOOL, IUnknown, Interface, PCWSTR, w};

use crate::corners::{Corners, Cutter};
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

impl ViewerStats {
    /// Such as "1080p · 60 fps · 6.2 Mbit/s".
    pub fn text(&self) -> String {
        let rate = crate::rate_text(self.bitrate);
        format!("{} · {} fps · {rate}", sharpness((self.width, self.height)), self.fps)
    }
}

struct Shared {
    /// Asks for a key frame.
    lost: Box<dyn Fn() + Send + Sync>,
    stop: AtomicBool,
    failed: AtomicBool,
    /// Whether it is drawn in a window of its own, and whether that takes the keyboard when it opens.
    outside: AtomicBool,
    focus: AtomicBool,
    window: AtomicIsize,
    /// How large the picture in the app is, in real pixels: the width in the upper half, the height in the lower.
    size: AtomicU64,
    /// And how round its corners are.
    corners: Mutex<Corners>,
    /// Whether there has been a picture there yet.
    drawn: AtomicBool,
    stats: Mutex<ViewerStats>,
    problem: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The stream as it is drawn for the app's window.
#[derive(Clone)]
pub struct Surface(IDXGISwapChain1);

// SAFETY: a swap chain may be used from any thread, and the graphics device it belongs to is protected (see `Gpu::new`).
unsafe impl Send for Surface {}

impl Surface {
    /// Shows it in one of the window's visuals, handed over as the interface toolkit does it: an `IUnknown` in a box.
    pub fn show_in(&self, visual: Box<dyn Any>) -> Result<()> {
        let visual = visual.downcast::<IUnknown>().map_err(|_| anyhow!("this window cannot show streams"))?;
        unsafe { visual.cast::<IDCompositionVisual>()?.SetContent(&self.0)? };
        Ok(())
    }
}

/// Watches until this is dropped.
pub struct Viewer {
    shared: Arc<Shared>,
    surface: Surface,
}

impl Viewer {
    /// Starts out in the app's window: see `surface` and `set_size`. `lost` is called when a picture was damaged, so
    /// that only a key frame helps.
    pub fn start(
        title: String,
        frames: async_channel::Receiver<Arc<VideoFrame>>,
        lost: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            lost: Box::new(lost),
            stop: AtomicBool::default(),
            failed: AtomicBool::default(),
            outside: AtomicBool::default(),
            focus: AtomicBool::default(),
            window: AtomicIsize::default(),
            size: AtomicU64::default(),
            corners: Mutex::default(),
            drawn: AtomicBool::default(),
            stats: Mutex::default(),
            problem: Mutex::default(),
        });
        let (ready, started) = channel();
        let thread_shared = shared.clone();
        std::thread::Builder::new()
            .name("earlybird-viewer".into())
            .spawn(move || run(&title, &frames, &thread_shared, &ready))?;
        let surface = started.recv().map_err(|_| anyhow!("the viewer stopped before it started"))??;
        Ok(Self { shared, surface })
    }

    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    /// How large to draw it for the app's window, in real pixels. Nothing is drawn there while either is zero.
    pub fn set_size(&self, width: u32, height: u32) {
        self.shared.size.store(u64::from(width) << 32 | u64::from(height), Ordering::Relaxed);
    }

    /// How round its corners are in the app's window.
    pub fn set_corners(&self, corners: Corners) {
        *lock(&self.shared.corners) = corners;
    }

    /// Goes on in a window of its own. With `focus`, that takes the keyboard, as a window someone asked for should.
    pub fn pop_out(&self, focus: bool) {
        self.shared.focus.store(focus, Ordering::Relaxed);
        self.shared.outside.store(true, Ordering::Relaxed);
    }

    /// Goes on in the app's window, as it does when the person closes its own.
    pub fn bring_back(&self) {
        self.shared.outside.store(false, Ordering::Relaxed);
    }

    pub fn is_outside(&self) -> bool {
        self.shared.outside.load(Ordering::Relaxed)
    }

    /// True once it has failed: see `problem`.
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed)
    }

    pub fn problem(&self) -> Option<String> {
        lock(&self.shared.problem).clone()
    }

    /// Whether there has been a picture for the app's window yet.
    pub fn has_picture(&self) -> bool {
        self.shared.drawn.load(Ordering::Relaxed)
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
    /// Its thread ends by itself, so a window being dragged never holds up the app.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn run(
    title: &str,
    frames: &async_channel::Receiver<Arc<VideoFrame>>,
    shared: &Shared,
    ready: &Sender<Result<Surface>>,
) {
    ahead_of_others();
    // COM must outlive everything made with it, so it is declared first.
    let _media;
    let gpu;
    let mut decoder;
    let mut inside;
    match (|| -> Result<_> {
        let media = Media::start()?;
        let gpu = Gpu::new()?;
        let decoder = Decoder::new(&gpu)?;
        let inside = Screen::for_the_app(&gpu)?;
        Ok((media, gpu, decoder, inside))
    })() {
        Ok(started) => {
            (_media, gpu, decoder, inside) = started;
            let _ = ready.send(Ok(Surface(inside.chain.clone())));
        }
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    }
    if let Err(error) = watch(&gpu, &mut decoder, &mut inside, title, frames, shared) {
        *lock(&shared.problem) = Some(format!("The stream could not be shown: {error:#}"));
        shared.failed.store(true, Ordering::Relaxed);
    }
}

fn watch(
    gpu: &Gpu,
    decoder: &mut Decoder,
    inside: &mut Screen,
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
    let mut outside: Option<Outside> = None;
    let mut now_arriving = format!("{title} · waiting for the picture…");
    while !shared.stop.load(Ordering::Relaxed) {
        let mut repaint = false;
        if let Some(Outside { window, .. }) = &mut outside {
            let events = window.pump();
            if events.close {
                shared.outside.store(false, Ordering::Relaxed);
            }
            if events.fill_screen {
                window.toggle_fullscreen();
            }
            if events.leave_screen {
                window.leave_fullscreen();
            }
            repaint = events.repaint;
        }
        if shared.outside.load(Ordering::Relaxed) != outside.is_some() {
            outside = match outside.take() {
                Some(_) => None,
                None => Some(Outside::open(gpu, &now_arriving, shared)?),
            };
            repaint = true;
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
        if let Some(picture) = decoder.picture() {
            let (screen, size, corners) = match &mut outside {
                // Windows rounds that one itself.
                Some(Outside { screen, window }) => (screen, window.size()?, Corners::default()),
                None => {
                    let size = shared.size.load(Ordering::Relaxed);
                    (&mut *inside, ((size >> 32) as u32, size as u32), *lock(&shared.corners))
                }
            };
            if fresh || repaint || size != screen.size || corners != screen.corners {
                screen.draw(gpu, picture, size, corners)?;
                if outside.is_none() && size.0 > 0 && size.1 > 0 {
                    shared.drawn.store(true, Ordering::Relaxed);
                }
            }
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
                now_arriving = format!("{title} · {}", stats.text());
                if let Some(Outside { window, .. }) = &outside {
                    window.set_title(&now_arriving);
                }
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

/// A window of its own, and what is drawn in it, which goes first.
struct Outside {
    screen: Screen,
    window: Window,
}

impl Outside {
    fn open(gpu: &Gpu, title: &str, shared: &Shared) -> Result<Self> {
        let window = Window::open(title, shared.focus.load(Ordering::Relaxed))?;
        shared.window.store(window.handle.0 as isize, Ordering::Relaxed);
        Ok(Self { screen: Screen::for_window(gpu, window.handle)?, window })
    }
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

    /// How large what can be drawn in it is. Nothing while it is minimised.
    fn size(&self) -> Result<(u32, u32)> {
        let mut client = RECT::default();
        unsafe { GetClientRect(self.handle, &mut client)? };
        Ok((client.right.max(0) as u32, client.bottom.max(0) as u32))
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

/// What the graphics card draws to.
struct Screen {
    chain: IDXGISwapChain1,
    size: (u32, u32),
    /// The converter and the picture size it was made for.
    converter: Option<(Converter, (u32, u32))>,
    corners: Corners,
    /// Takes them off, unless they are square.
    cutter: Option<Cutter>,
}

impl Screen {
    fn new(chain: IDXGISwapChain1) -> Self {
        Self { chain, size: (0, 0), converter: None, corners: Corners::default(), cutter: None }
    }

    fn description() -> DXGI_SWAP_CHAIN_DESC1 {
        DXGI_SWAP_CHAIN_DESC1 {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        }
    }

    fn factory(gpu: &Gpu) -> Result<IDXGIFactory2> {
        let device: IDXGIDevice = gpu.device.cast()?;
        Ok(unsafe { device.GetAdapter()?.GetParent()? })
    }

    fn for_window(gpu: &Gpu, window: HWND) -> Result<Self> {
        let factory = Self::factory(gpu)?;
        let chain = unsafe {
            let chain = factory.CreateSwapChainForHwnd(&gpu.device, window, &Self::description(), None, None)?;
            factory.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER)?;
            chain
        };
        Ok(Self::new(chain))
    }

    /// Belongs to no window: the app places it in its own.
    fn for_the_app(gpu: &Gpu) -> Result<Self> {
        // It needs a size from the start, and gets the right one with the first picture.
        // What is behind it shows where its corners are cut off.
        let alpha = DXGI_ALPHA_MODE_PREMULTIPLIED;
        let description = DXGI_SWAP_CHAIN_DESC1 { Width: 16, Height: 9, AlphaMode: alpha, ..Self::description() };
        let chain = unsafe { Self::factory(gpu)?.CreateSwapChainForComposition(&gpu.device, &description, None)? };
        Ok(Self::new(chain))
    }

    fn draw(&mut self, gpu: &Gpu, picture: Picture<'_>, size: (u32, u32), corners: Corners) -> Result<()> {
        self.corners = corners;
        if size.0 == 0 || size.1 == 0 {
            self.size = size;
            return Ok(()); // Out of sight.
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
        if self.cutter.as_ref().is_none_or(|cutter| !cutter.fits(corners, size)) {
            self.cutter = Cutter::new(gpu, corners, size)?;
        }
        let (converter, _) = self.converter.as_ref().context("no converter")?;
        unsafe {
            let back: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            converter.draw(gpu, picture.texture, 0, picture.visible, &back)?;
            if let Some(cutter) = &self.cutter {
                cutter.cut(&back)?;
            }
            self.chain.Present(0, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }
}
