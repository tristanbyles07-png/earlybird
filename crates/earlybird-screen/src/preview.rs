//! What a screen or window shows right now, made small, for choosing what to share.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use crate::capture::Captured;
use crate::d3d::{Colour, Converter, Gpu, fit};
use crate::mf::Media;
use crate::share::Input;
use crate::sources::Source;

/// How long a window gets to hand over its first picture.
const GLIMPSE_PATIENCE: Duration = Duration::from_millis(500);
/// Glimpses are drawn this much larger and then evened out: a screen loses too much in one large step.
const FINER: u32 = 3;

/// Its pixels are blue, green, red and alpha.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Picture {
    /// Each block of `FINER` by `FINER` pixels as one.
    fn evened(self) -> Self {
        let (width, height) = (self.width / FINER, self.height / FINER);
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
            let block = (0..FINER * FINER).map(|n| {
                let (across, down) = (x * FINER + n % FINER, y * FINER + n / FINER);
                ((down * self.width + across) * 4) as usize
            });
            for channel in 0..4 {
                let sum: u32 = block.clone().map(|at| u32::from(self.pixels[at + channel])).sum();
                pixels.push((sum / (FINER * FINER)) as u8);
            }
        }
        Self { width, height, pixels }
    }
}

/// Draws pictures of any size into ones that fit in `room`.
struct Painter {
    room: (u32, u32),
    tools: Option<Tools>,
}

struct Tools {
    /// The size of the textures that come in, and of what they show.
    from: ((u32, u32), (u32, u32)),
    converter: Converter,
    small: ID3D11Texture2D,
    size: (u32, u32),
}

impl Painter {
    fn new(room: (u32, u32)) -> Self {
        Self { room, tools: None }
    }

    fn paint(&mut self, gpu: &Gpu, captured: &Captured<'_>) -> Result<Picture> {
        let mut description = D3D11_TEXTURE2D_DESC::default();
        unsafe { captured.texture.GetDesc(&mut description) };
        let from = ((description.Width, description.Height), captured.size);
        if self.tools.as_ref().is_none_or(|tools| tools.from != from) {
            let placed = fit(captured.size, self.room);
            let size = ((placed.right - placed.left).max(1) as u32, (placed.bottom - placed.top).max(1) as u32);
            let converter = Converter::new(gpu, from.0, Colour::Rgb, size, Colour::Rgb)?;
            let small = gpu.texture(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM)?;
            self.tools = Some(Tools { from, converter, small, size });
        }
        let Tools { converter, small, size: (width, height), .. } =
            self.tools.as_ref().context("nothing to draw with")?;
        let whole = RECT { left: 0, top: 0, right: captured.size.0 as i32, bottom: captured.size.1 as i32 };
        converter.draw(gpu, captured.texture, 0, whole, small)?;
        let row_bytes = *width as usize * 4;
        let mut pixels = gpu.read(small, |data, pitch| {
            let mut pixels = Vec::with_capacity(row_bytes * *height as usize);
            for row in 0..*height as usize {
                pixels.extend_from_slice(unsafe { std::slice::from_raw_parts(data.add(row * pitch), row_bytes) });
            }
            pixels
        })?;
        // A window's see-through edges would let whatever is behind the picture shine through.
        pixels.iter_mut().skip(3).step_by(4).for_each(|alpha| *alpha = 255);
        Ok(Picture { width: *width, height: *height, pixels })
    }
}

/// Shows a screen or window as it changes, until this is dropped.
pub struct Preview {
    stop: Arc<AtomicBool>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        // It notices soon enough; nobody has to wait for that.
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Preview {
    /// Sends pictures that fit in `room`, at most `fps` a second, leaving out those nobody has taken in time. The last
    /// thing sent is why it ended, unless that is because this was dropped.
    pub fn start(
        source: Source,
        room: (u32, u32),
        fps: u32,
        pictures: async_channel::Sender<Result<Picture>>,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::Builder::new().name("earlybird-preview".into()).spawn(move || {
            if let Err(error) = watch(&source, room, fps, &pictures, &stopped) {
                let _ = pictures.send_blocking(Err(error));
            }
        })?;
        Ok(Self { stop })
    }
}

fn watch(
    source: &Source,
    room: (u32, u32),
    fps: u32,
    pictures: &async_channel::Sender<Result<Picture>>,
    stop: &AtomicBool,
) -> Result<()> {
    let _media = Media::start()?;
    let gpu = Gpu::new()?;
    let mut input = Input::open(&gpu, source, fps, false)?;
    let mut painter = Painter::new(room);
    let apart = Duration::from_secs(1) / fps.max(1);
    let mut due = Instant::now();
    while !stop.load(Ordering::Relaxed) && !pictures.is_closed() {
        if input.closed() {
            return Err(anyhow!("it was closed"));
        }
        let patience = due.saturating_duration_since(Instant::now());
        input.wait(if patience.is_zero() { Duration::from_millis(50) } else { patience });
        if input.has_new() && Instant::now() >= due && !pictures.is_full() {
            due = (due + apart).max(Instant::now());
            if let Some(picture) = input.take(&gpu, |captured| painter.paint(&gpu, &captured))? {
                let _ = pictures.try_send(Ok(picture));
            }
        }
    }
    Ok(())
}

/// Sends one small picture of each source, with its place in the list, as they come. Those that have none now are left
/// out, and so are all of them on a Windows that would draw a border around each. Stops when nobody receives.
pub fn glimpses(sources: Vec<Source>, room: (u32, u32), found: async_channel::Sender<(usize, Picture)>) -> Result<()> {
    std::thread::Builder::new().name("earlybird-glimpses".into()).spawn(move || {
        let Ok(_media) = Media::start() else { return };
        let Ok(gpu) = Gpu::new() else { return };
        for (place, source) in sources.iter().enumerate() {
            if found.is_closed() {
                return;
            }
            if let Ok(Some(picture)) = glimpse(&gpu, source, (room.0 * FINER, room.1 * FINER)) {
                let _ = found.try_send((place, picture.evened()));
            }
        }
    })?;
    Ok(())
}

fn glimpse(gpu: &Gpu, source: &Source, room: (u32, u32)) -> Result<Option<Picture>> {
    if matches!(source, Source::Window { minimized: true, .. }) {
        return Ok(None);
    }
    let mut input = Input::open(gpu, source, 60, true)?;
    let deadline = Instant::now() + GLIMPSE_PATIENCE;
    while !input.has_new() && Instant::now() < deadline {
        input.wait(Duration::from_millis(20));
    }
    input.take(gpu, |captured| Painter::new(room).paint(gpu, &captured))
}
