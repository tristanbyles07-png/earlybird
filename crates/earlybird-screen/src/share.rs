//! The sharing side: a thread that captures a screen or window, fits it into at most 1920×1080, encodes it and hands
//! the pictures on.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12};

use crate::VideoFrame;
use crate::capture::{Capture, Captured};
use crate::d3d::{Colour, Converter, Gpu};
use crate::encoder::{Encoder, EncoderSettings};
use crate::mf::Media;
use crate::pattern::Pattern;
use crate::sound::{Sound, Tap};
use crate::sources::Source;

/// Send a picture at least this often, so viewers who joined a still screen get it and the numbers stay current.
const AT_LEAST_EVERY: Duration = Duration::from_secs(1);
/// How long a new size must last before the encoder is rebuilt for it, so dragging a window's edge doesn't thrash.
const RESIZE_SETTLES: Duration = Duration::from_millis(500);
const PATTERN_SIZE: (u32, u32) = (1280, 720);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareSettings {
    pub fps: u32,
    /// Bits per second.
    pub bitrate: u32,
}

/// What is being sent, measured over the last second.
#[derive(Clone, Debug, Default)]
pub struct ShareStats {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Bits per second.
    pub bitrate: u64,
    pub encoder: String,
    pub hardware: bool,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    key_wanted: AtomicBool,
    stats: Mutex<ShareStats>,
    /// Why the share ended by itself.
    problem: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Sharing runs until this is dropped, the window closes or something fails.
pub struct Share {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    sound: Option<Sound>,
    /// Why there is no sound, if it was asked for.
    no_sound: Option<String>,
}

impl Share {
    /// Shares `source` into `frames`. With `sound`, the computer's sound that goes with it is sent there too, as
    /// 48 kHz stereo; if Windows cannot capture it, the pictures are still shared and `sound_problem` says why.
    pub fn start(
        source: Source,
        settings: ShareSettings,
        frames: async_channel::Sender<Arc<VideoFrame>>,
        sound: Option<async_channel::Sender<Vec<f32>>>,
    ) -> Result<Self> {
        let tap = sound.as_ref().map(|_| Tap::of(&source));
        let shared = Arc::new(Shared::default());
        let (ready, started) = channel();
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("earlybird-share".into())
            .spawn(move || run(source, settings, frames, &thread_shared, &ready))?;
        let mut share = Self { shared, thread: Some(thread), sound: None, no_sound: None };
        started.recv().map_err(|_| anyhow!("screen sharing stopped before it started"))??;
        if let Some((tap, chunks)) = tap.zip(sound) {
            match Sound::start(tap, chunks) {
                Ok(sound) => share.sound = Some(sound),
                Err(error) => share.no_sound = Some(format!("The computer's sound is not shared: {error:#}")),
            }
        }
        Ok(share)
    }

    /// Makes the next picture one a new viewer can start from.
    pub fn request_key_frame(&self) {
        self.shared.key_wanted.store(true, Ordering::Relaxed);
    }

    /// The same as `request_key_frame`, for code that does not hold the share.
    pub fn key_requests(&self) -> impl Fn() + Send + Sync + use<> {
        let shared = self.shared.clone();
        move || shared.key_wanted.store(true, Ordering::Relaxed)
    }

    /// Set when the sound asked for is not being shared.
    pub fn sound_problem(&self) -> Option<String> {
        self.no_sound.clone().or_else(|| self.sound.as_ref()?.problem())
    }

    pub fn stats(&self) -> ShareStats {
        lock(&self.shared.stats).clone()
    }

    /// Set once sharing has ended by itself.
    pub fn problem(&self) -> Option<String> {
        lock(&self.shared.problem).clone()
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    source: Source,
    settings: ShareSettings,
    frames: async_channel::Sender<Arc<VideoFrame>>,
    shared: &Shared,
    ready: &Sender<Result<()>>,
) {
    // COM must outlive everything made with it, so it is declared first.
    let _media;
    let gpu;
    let mut input;
    let mut pipeline;
    match (|| -> Result<_> {
        let media = Media::start()?;
        let gpu = Gpu::new()?;
        let input = Input::open(&gpu, &source, settings.fps)?;
        let pipeline = Pipeline::new(&gpu, input.size(), settings)?;
        Ok((media, gpu, input, pipeline))
    })() {
        Ok(started) => {
            (_media, gpu, input, pipeline) = started;
            let _ = ready.send(Ok(()));
        }
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    }
    lock(&shared.stats).encoder = pipeline.encoder.name.clone();
    lock(&shared.stats).hardware = pipeline.encoder.hardware;
    if let Err(error) = share(&gpu, &mut input, &mut pipeline, settings, &frames, shared) {
        *lock(&shared.problem) = Some(format!("Screen sharing stopped: {error:#}"));
    }
}

fn share(
    gpu: &Gpu,
    input: &mut Input,
    pipeline: &mut Pipeline,
    settings: ShareSettings,
    frames: &async_channel::Sender<Arc<VideoFrame>>,
    shared: &Shared,
) -> Result<()> {
    let started = Instant::now();
    let interval = Duration::from_secs(1) / settings.fps.max(1);
    let mut due = started;
    let mut last_sent = started;
    let mut measured = (started, 0u32, 0u64);
    let mut resized_since = None;
    while !shared.stop.load(Ordering::Relaxed) {
        if input.closed() {
            *lock(&shared.problem) = Some("The window you were sharing was closed.".into());
            break;
        }
        // Wait for a new picture, or for the moment the one in hand may be sent.
        let now = Instant::now();
        let patience = match input.has_new() {
            true => due.saturating_duration_since(now),
            false => Duration::from_millis(5),
        };
        input.wait(patience);

        let now = Instant::now();
        // A little early is better than a whole screen refresh late.
        let on_time = now + Duration::from_millis(2) >= due;
        let mut send = false;
        if input.has_new() && on_time {
            send = input.take(gpu, |captured| pipeline.draw(gpu, captured))?.is_some();
        }
        let key_wanted = shared.key_wanted.load(Ordering::Relaxed);
        if !send && pipeline.has_picture() && (key_wanted && on_time || now - last_sent >= AT_LEAST_EVERY) {
            send = true;
        }

        let mut out = Vec::new();
        if send {
            let force_key = shared.key_wanted.swap(false, Ordering::Relaxed);
            out = pipeline.encode(gpu, started.elapsed().as_micros() as u64, force_key)?;
            last_sent = now;
            due = (due + interval).max(now);
        }
        out.extend(pipeline.encoder.collect()?);
        for frame in out {
            measured.1 += 1;
            measured.2 += frame.data.len() as u64;
            match frames.try_send(Arc::new(frame)) {
                Ok(()) => {}
                // The pictures after a lost one can't be shown, so start afresh with a key frame.
                Err(async_channel::TrySendError::Full(_)) => shared.key_wanted.store(true, Ordering::Relaxed),
                Err(async_channel::TrySendError::Closed(_)) => return Ok(()),
            }
        }

        // Rebuild the encoder when the shared thing has settled at a different size.
        if pipeline.output != send_size(pipeline.content) {
            let since = *resized_since.get_or_insert(now);
            if now - since >= RESIZE_SETTLES {
                pipeline.rebuild(gpu, settings)?;
                resized_since = None;
                due = now;
            }
        } else {
            resized_since = None;
        }

        let elapsed = measured.0.elapsed();
        if elapsed >= Duration::from_secs(1) {
            let mut stats = lock(&shared.stats);
            (stats.width, stats.height) = pipeline.output;
            stats.fps = (f64::from(measured.1) / elapsed.as_secs_f64()).round() as u32;
            stats.bitrate = (measured.2 as f64 * 8.0 / elapsed.as_secs_f64()) as u64;
            measured = (Instant::now(), 0, 0);
        }
    }
    Ok(())
}

/// The size to send a source at: at most 1920 on the long side and 1080 on the short one, the same shape, even sides.
pub fn send_size(source: (u32, u32)) -> (u32, u32) {
    let (width, height) = (f64::from(source.0.max(1)), f64::from(source.1.max(1)));
    let scale = (1920.0 / width.max(height)).min(1080.0 / width.min(height)).min(1.0);
    let even = |side: f64| (side * scale).round() as u32 / 2 * 2;
    // Encoders refuse tiny pictures; small windows are padded with black instead.
    (even(width).max(160), even(height).max(96))
}

/// Where pictures come from.
enum Input {
    Live(Capture),
    Pattern { pattern: Box<Pattern>, texture: ID3D11Texture2D, count: u64, due: Instant, interval: Duration },
}

impl Input {
    fn open(gpu: &Gpu, source: &Source, fps: u32) -> Result<Self> {
        Ok(match source {
            Source::Pattern => {
                let (width, height) = PATTERN_SIZE;
                Input::Pattern {
                    pattern: Box::new(Pattern::new(width, height)),
                    texture: gpu.texture(width, height, DXGI_FORMAT_B8G8R8A8_UNORM)?,
                    count: 0,
                    due: Instant::now(),
                    interval: Duration::from_secs(1) / fps.max(1),
                }
            }
            _ => Input::Live(Capture::new(gpu, source)?),
        })
    }

    fn size(&self) -> (u32, u32) {
        match self {
            Input::Live(capture) => capture.size(),
            Input::Pattern { pattern, .. } => (pattern.width, pattern.height),
        }
    }

    fn closed(&self) -> bool {
        matches!(self, Input::Live(capture) if capture.closed())
    }

    fn wait(&mut self, patience: Duration) {
        match self {
            Input::Live(capture) => capture.wait(patience),
            Input::Pattern { due, .. } => {
                let until = due.saturating_duration_since(Instant::now());
                std::thread::sleep(if until.is_zero() { patience } else { patience.min(until) });
            }
        }
    }

    fn has_new(&self) -> bool {
        match self {
            Input::Live(capture) => capture.has_new(),
            Input::Pattern { due, .. } => Instant::now() >= *due,
        }
    }

    fn take<T>(&mut self, gpu: &Gpu, with: impl FnOnce(Captured<'_>) -> Result<T>) -> Result<Option<T>> {
        match self {
            Input::Live(capture) => capture.take(with),
            Input::Pattern { pattern, texture, count, due, interval } => {
                pattern.draw(*count);
                *count += 1;
                *due = (*due + *interval).max(Instant::now());
                unsafe {
                    gpu.context.UpdateSubresource(
                        &*texture,
                        0,
                        None,
                        pattern.pixels.as_ptr().cast(),
                        pattern.width * 4,
                        0,
                    );
                }
                with(Captured { texture, size: (pattern.width, pattern.height) }).map(Some)
            }
        }
    }
}

/// From captured texture to encoded picture, for one size of source.
struct Pipeline {
    /// The size of the captured thing.
    content: (u32, u32),
    /// A copy of the newest captured picture and its texture's size, so it can be drawn again after a rebuild.
    last: Option<(ID3D11Texture2D, (u32, u32))>,
    converter: Option<(Converter, (u32, u32))>,
    output: (u32, u32),
    /// NV12 pictures used in turn, since the encoder may still be reading the last one.
    pictures: Vec<ID3D11Texture2D>,
    newest: Option<usize>,
    encoder: Encoder,
}

impl Pipeline {
    fn new(gpu: &Gpu, content: (u32, u32), settings: ShareSettings) -> Result<Self> {
        let output = send_size(content);
        let pictures = (0..4).map(|_| gpu.texture(output.0, output.1, DXGI_FORMAT_NV12)).collect::<Result<Vec<_>>>()?;
        let encoder = Encoder::new(
            gpu,
            EncoderSettings { width: output.0, height: output.1, fps: settings.fps, bitrate: settings.bitrate },
        )?;
        Ok(Self { content, last: None, converter: None, output, pictures, newest: None, encoder })
    }

    fn rebuild(&mut self, gpu: &Gpu, settings: ShareSettings) -> Result<()> {
        let last = self.last.take();
        *self = Self::new(gpu, self.content, settings)?;
        self.last = last;
        self.redraw(gpu)
    }

    fn has_picture(&self) -> bool {
        self.newest.is_some()
    }

    /// Takes a captured picture and resizes it into the next NV12 texture.
    fn draw(&mut self, gpu: &Gpu, captured: Captured<'_>) -> Result<()> {
        let mut description = D3D11_TEXTURE2D_DESC::default();
        unsafe { captured.texture.GetDesc(&mut description) };
        let size = (description.Width, description.Height);
        if self.last.as_ref().is_none_or(|(_, last)| *last != size) {
            self.last = Some((gpu.texture(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM)?, size));
        }
        if let Some((last, _)) = &self.last {
            unsafe { gpu.context.CopyResource(last, captured.texture) };
        }
        self.content = captured.size;
        self.redraw(gpu)
    }

    fn redraw(&mut self, gpu: &Gpu) -> Result<()> {
        let Some((last, size)) = &self.last else { return Ok(()) };
        if self.converter.as_ref().is_none_or(|(_, input)| input != size) {
            self.converter = Some((Converter::new(gpu, *size, Colour::Rgb, self.output, Colour::Video)?, *size));
        }
        let (converter, _) = self.converter.as_ref().context("no converter")?;
        let next = self.newest.map_or(0, |index| (index + 1) % self.pictures.len());
        let right = self.content.0.min(size.0) as i32;
        let bottom = self.content.1.min(size.1) as i32;
        converter.draw(gpu, last, 0, RECT { left: 0, top: 0, right, bottom }, &self.pictures[next])?;
        self.newest = Some(next);
        Ok(())
    }

    fn encode(&mut self, gpu: &Gpu, time_us: u64, force_key: bool) -> Result<Vec<VideoFrame>> {
        let picture = &self.pictures[self.newest.context("no picture yet")?];
        self.encoder.encode(gpu, picture, time_us, force_key)
    }
}

#[cfg(test)]
mod tests {
    use super::send_size;

    #[test]
    fn pictures_are_sent_at_up_to_full_hd() {
        assert_eq!(send_size((1920, 1080)), (1920, 1080));
        assert_eq!(send_size((2560, 1440)), (1920, 1080));
        assert_eq!(send_size((3440, 1440)), (1920, 804));
        assert_eq!(send_size((1080, 1920)), (1080, 1920));
        assert_eq!(send_size((801, 601)), (800, 600));
        assert_eq!(send_size((40, 30)), (160, 96));
    }
}
