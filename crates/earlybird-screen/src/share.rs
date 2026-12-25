//! The sharing side: a thread that captures a screen or window, fits it into the size chosen, encodes it and hands the
//! pictures on.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use earlybird_core::priority::ahead_of_others;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12};

use crate::VideoFrame;
use crate::camera::Camera;
use crate::capture::{Capture, Captured};
use crate::d3d::{Colour, Converter, Gpu};
use crate::encoder::{Encoder, EncoderSettings};
use crate::mf::Media;
use crate::pace::{Eased, Pace};
use crate::pattern::Pattern;
use crate::programs::Wanted;
use crate::sound::Sound;
use crate::sources::Source;

/// Send a picture at least this often, so viewers who joined a still screen get it and the numbers stay current.
const AT_LEAST_EVERY: Duration = Duration::from_secs(1);
/// How long a new size must last before the encoder is rebuilt for it, so dragging a window's edge doesn't thrash.
const RESIZE_SETTLES: Duration = Duration::from_millis(500);
const PATTERN_SIZE: (u32, u32) = (1280, 720);

/// How sharp a share is, named as video sites do: by the lines of a wide screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quality {
    P720,
    P1080,
    P1440,
}

impl Quality {
    pub const ALL: [Self; 3] = [Self::P720, Self::P1080, Self::P1440];

    pub fn lines(self) -> u32 {
        match self {
            Self::P720 => 720,
            Self::P1080 => 1080,
            Self::P1440 => 1440,
        }
    }

    /// The most a picture may have on its long side and its short one.
    fn room(self) -> (u32, u32) {
        (self.lines() * 16 / 9, self.lines())
    }

    /// Bits per second that keep it sharp when a lot moves.
    pub fn bitrate(self, fps: u32) -> u32 {
        let (calm, fast) = match self {
            Self::P720 => (3, 5),
            Self::P1080 => (6, 8),
            Self::P1440 => (10, 14),
        };
        (if fps > 30 { fast } else { calm }) * 1_000_000
    }

    /// The sharpest that a source of this size can fill.
    pub fn best_for(size: (u32, u32)) -> Self {
        let fills = |quality: &Self| {
            let (long, short) = quality.room();
            size.0.max(size.1) >= long || size.0.min(size.1) >= short
        };
        Self::ALL.into_iter().rev().find(fills).unwrap_or(Self::P720)
    }
}

/// What to call pictures of this size, such as "1080p".
pub fn sharpness(size: (u32, u32)) -> String {
    let (long, short) = (size.0.max(size.1), size.0.min(size.1));
    let named = Quality::ALL.into_iter().find(|quality| {
        let room = quality.room();
        (long == room.0 && short <= room.1) || (short == room.1 && long <= room.0)
    });
    format!("{}p", named.map_or(short, Quality::lines))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareSettings {
    pub fps: u32,
    pub quality: Quality,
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
    /// Why it is less than was chosen.
    pub eased: Option<Eased>,
}

struct Shared {
    stop: AtomicBool,
    key_wanted: AtomicBool,
    /// What the connections carry, in bits a second.
    carried: AtomicU32,
    stats: Mutex<ShareStats>,
    /// Why the share ended by itself.
    problem: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Asks a share for something, from wherever.
#[derive(Clone)]
pub struct Control(Arc<Shared>);

impl Control {
    /// Makes the next picture one a new viewer can start from.
    pub fn request_key_frame(&self) {
        self.0.key_wanted.store(true, Ordering::Relaxed);
    }

    /// Has the pictures take no more than this many bits a second.
    pub fn set_bitrate(&self, bitrate: u32) {
        self.0.carried.store(bitrate, Ordering::Relaxed);
    }
}

/// What makes the pictures small.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum With {
    /// The graphics card if it can.
    Best,
    /// The processor, as on a computer without one that can.
    #[cfg_attr(not(test), expect(dead_code, reason = "only tests choose it"))]
    Processor,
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
        Self::start_with(With::Best, source, settings, frames, sound)
    }

    pub(crate) fn start_with(
        with: With,
        source: Source,
        settings: ShareSettings,
        frames: async_channel::Sender<Arc<VideoFrame>>,
        sound: Option<async_channel::Sender<Vec<f32>>>,
    ) -> Result<Self> {
        let wanted = sound.as_ref().and_then(|_| Wanted::of(&source));
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            key_wanted: AtomicBool::new(false),
            carried: AtomicU32::new(u32::MAX),
            stats: Mutex::default(),
            problem: Mutex::default(),
        });
        let (ready, started) = channel();
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("earlybird-share".into())
            .spawn(move || run(with, source, settings, frames, &thread_shared, &ready))?;
        let mut share = Self { shared, thread: Some(thread), sound: None, no_sound: None };
        started.recv().map_err(|_| anyhow!("screen sharing stopped before it started"))??;
        if let Some((wanted, chunks)) = wanted.zip(sound) {
            match Sound::start(wanted, chunks) {
                Ok(sound) => share.sound = Some(sound),
                Err(error) => share.no_sound = Some(format!("The computer's sound is not shared: {error:#}")),
            }
        }
        Ok(share)
    }

    /// For code that does not hold the share.
    pub fn control(&self) -> Control {
        Control(self.shared.clone())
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
    with: With,
    source: Source,
    settings: ShareSettings,
    frames: async_channel::Sender<Arc<VideoFrame>>,
    shared: &Shared,
    ready: &Sender<Result<()>>,
) {
    ahead_of_others();
    // COM must outlive everything made with it, so it is declared first.
    let _media;
    let gpu;
    let mut input;
    let mut pipeline;
    match (|| -> Result<_> {
        let media = Media::start()?;
        let gpu = Gpu::new()?;
        let input = Input::open(&gpu, &source, settings.fps, false)?;
        let pipeline = Pipeline::new(&gpu, with, input.size(), settings)?;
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
    let mut pace = Pace::new(settings);
    let mut due = started;
    // Time spent making pictures, and how many.
    let mut worked = (Duration::ZERO, 0u32);
    let mut last_sent = started;
    let mut measured = (started, 0u32, 0u64);
    let mut resized_since = None;
    while !shared.stop.load(Ordering::Relaxed) {
        if input.closed() {
            let why = match input {
                Input::Camera { .. } => "Your camera is gone, so nobody sees it any more.",
                _ => "The window you were sharing was closed.",
            };
            *lock(&shared.problem) = Some(why.into());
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
        pace.carry(shared.carried.load(Ordering::Relaxed));
        // A little early is better than a whole screen refresh late.
        let on_time = now + Duration::from_millis(2) >= due;
        let drawn = input.has_new() && on_time && input.take(gpu, |captured| pipeline.draw(gpu, captured))?.is_some();
        // When nothing changes, the last one is sent again: now and then, and to whoever has just joined.
        let wanted = shared.key_wanted.load(Ordering::Relaxed) && on_time || now - last_sent >= AT_LEAST_EVERY;

        let mut out = Vec::new();
        if drawn || pipeline.has_picture() && wanted {
            let force_key = shared.key_wanted.swap(false, Ordering::Relaxed);
            pipeline.encoder.set_bitrate(pace.bitrate());
            out = pipeline.encode(gpu, started.elapsed().as_micros() as u64, force_key)?;
            worked = (worked.0 + now.elapsed(), worked.1 + 1);
            last_sent = now;
            due = (due + Duration::from_secs(1) / pace.settings().fps.max(1)).max(now);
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

        // A new pace needs a new encoder: they are told the pictures a second once.
        if pipeline.settings != pace.settings() {
            pipeline.rebuild(gpu, pace.settings())?;
            resized_since = None;
        } else if pipeline.output != send_size(pipeline.content, pipeline.settings.quality) {
            // The same when the shared thing has settled at a different size.
            let since = *resized_since.get_or_insert(now);
            if now - since >= RESIZE_SETTLES {
                pipeline.rebuild(gpu, pace.settings())?;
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
            // A graphics card does not hold up the rest, however long it takes.
            if !pipeline.encoder.hardware && worked.1 > 0 {
                let each = worked.0.as_secs_f32() / worked.1 as f32;
                pace.worked(each * pace.settings().fps as f32);
            }
            worked = (Duration::ZERO, 0);
            stats.eased = pace.eased();
        }
    }
    Ok(())
}

/// The size to send a source at: no larger than the quality allows or than it is, the same shape, even sides.
fn send_size(source: (u32, u32), quality: Quality) -> (u32, u32) {
    let (width, height) = (f64::from(source.0.max(1)), f64::from(source.1.max(1)));
    let (long, short) = quality.room();
    let scale = (f64::from(long) / width.max(height)).min(f64::from(short) / width.min(height)).min(1.0);
    let even = |side: f64| (side * scale).round() as u32 / 2 * 2;
    // Encoders refuse tiny pictures; small windows are padded with black instead.
    (even(width).max(160), even(height).max(96))
}

/// Where pictures come from.
pub(crate) enum Input {
    Live(Capture),
    /// With the number of the picture that was last taken, and what that is in.
    Camera {
        camera: Arc<Camera>,
        size: (u32, u32),
        taken: u64,
        texture: ID3D11Texture2D,
    },
    Pattern {
        pattern: Box<Pattern>,
        texture: ID3D11Texture2D,
        count: u64,
        due: Instant,
        interval: Duration,
    },
}

impl Input {
    /// With `quietly`, only if Windows draws nothing around what is captured.
    pub fn open(gpu: &Gpu, source: &Source, fps: u32, quietly: bool) -> Result<Self> {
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
            Source::Camera { .. } if quietly => bail!("a camera would show a light"),
            Source::Camera { id, .. } => {
                let camera = Camera::open(id)?;
                let size = camera.newest(0).context("the camera sends no picture")?.0.size;
                let texture = gpu.texture(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM)?;
                Input::Camera { camera, size, taken: 0, texture }
            }
            _ => Input::Live(Capture::new(gpu, source, quietly)?),
        })
    }

    fn size(&self) -> (u32, u32) {
        match self {
            Input::Live(capture) => capture.size(),
            Input::Camera { size, .. } => *size,
            Input::Pattern { pattern, .. } => (pattern.width, pattern.height),
        }
    }

    pub fn closed(&self) -> bool {
        match self {
            Input::Live(capture) => capture.closed(),
            Input::Camera { camera, .. } => camera.ended().is_some(),
            Input::Pattern { .. } => false,
        }
    }

    pub fn wait(&mut self, patience: Duration) {
        match self {
            Input::Live(capture) => capture.wait(patience),
            Input::Camera { camera, taken, .. } => camera.wait(*taken, patience),
            Input::Pattern { due, .. } => {
                let until = due.saturating_duration_since(Instant::now());
                std::thread::sleep(if until.is_zero() { patience } else { patience.min(until) });
            }
        }
    }

    pub fn has_new(&self) -> bool {
        match self {
            Input::Live(capture) => capture.has_new(),
            Input::Camera { camera, taken, .. } => camera.newest(*taken).is_some(),
            Input::Pattern { due, .. } => Instant::now() >= *due,
        }
    }

    pub fn take<T>(&mut self, gpu: &Gpu, with: impl FnOnce(Captured<'_>) -> Result<T>) -> Result<Option<T>> {
        match self {
            Input::Live(capture) => capture.take(with),
            Input::Camera { camera, size, taken, texture } => {
                let Some((still, number)) = camera.newest(*taken) else { return Ok(None) };
                *taken = number;
                if *size != still.size {
                    *size = still.size;
                    *texture = gpu.texture(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM)?;
                }
                upload(gpu, texture, &still.pixels, size.0);
                with(Captured { texture, size: *size }).map(Some)
            }
            Input::Pattern { pattern, texture, count, due, interval } => {
                pattern.draw(*count);
                *count += 1;
                *due = (*due + *interval).max(Instant::now());
                upload(gpu, texture, &pattern.pixels, pattern.width);
                with(Captured { texture, size: (pattern.width, pattern.height) }).map(Some)
            }
        }
    }
}

/// Puts pixels into a texture of exactly their size.
fn upload(gpu: &Gpu, texture: &ID3D11Texture2D, pixels: &[u8], width: u32) {
    let mut description = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut description) };
    let whole = description.Width as usize * description.Height as usize * 4;
    if width != description.Width || pixels.len() < whole {
        return; // Windows would read past the end.
    }
    // SAFETY: there are as many pixels as the texture takes, as just checked.
    unsafe { gpu.context.UpdateSubresource(texture, 0, None, pixels.as_ptr().cast(), width * 4, 0) };
}

/// From captured texture to encoded picture, for one size of source.
struct Pipeline {
    with: With,
    settings: ShareSettings,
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
    fn new(gpu: &Gpu, with: With, content: (u32, u32), settings: ShareSettings) -> Result<Self> {
        let output = send_size(content, settings.quality);
        let pictures = (0..4).map(|_| gpu.texture(output.0, output.1, DXGI_FORMAT_NV12)).collect::<Result<Vec<_>>>()?;
        let bitrate = settings.quality.bitrate(settings.fps);
        let wanted = EncoderSettings { width: output.0, height: output.1, fps: settings.fps, bitrate };
        let encoder = match with {
            With::Best => Encoder::new(gpu, wanted)?,
            With::Processor => Encoder::software(wanted)?,
        };
        Ok(Self { with, settings, content, last: None, converter: None, output, pictures, newest: None, encoder })
    }

    fn rebuild(&mut self, gpu: &Gpu, settings: ShareSettings) -> Result<()> {
        let last = self.last.take();
        *self = Self::new(gpu, self.with, self.content, settings)?;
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
    use super::Quality::{P720, P1080, P1440};
    use super::{Quality, send_size, sharpness};

    #[test]
    fn pictures_are_as_large_as_was_chosen_at_most() {
        assert_eq!(send_size((1920, 1080), P1080), (1920, 1080));
        assert_eq!(send_size((2560, 1440), P1080), (1920, 1080));
        assert_eq!(send_size((2560, 1440), P1440), (2560, 1440));
        assert_eq!(send_size((3840, 2160), P1440), (2560, 1440));
        assert_eq!(send_size((1920, 1080), P720), (1280, 720));
        // Never larger than it is.
        assert_eq!(send_size((1920, 1080), P1440), (1920, 1080));
        assert_eq!(send_size((3440, 1440), P1080), (1920, 804));
        assert_eq!(send_size((1080, 1920), P1080), (1080, 1920));
        assert_eq!(send_size((801, 601), P720), (800, 600));
        assert_eq!(send_size((40, 30), P720), (160, 96));
    }

    #[test]
    fn sizes_go_by_their_usual_names() {
        assert_eq!(sharpness((1920, 1080)), "1080p");
        assert_eq!(sharpness((1920, 804)), "1080p");
        assert_eq!(sharpness((1080, 1920)), "1080p");
        assert_eq!(sharpness((2560, 1440)), "1440p");
        assert_eq!(sharpness((1280, 720)), "720p");
        assert_eq!(sharpness((800, 600)), "600p");
    }

    #[test]
    fn a_screen_offers_what_it_can_fill() {
        assert_eq!(Quality::best_for((1920, 1080)), P1080);
        assert_eq!(Quality::best_for((1920, 1200)), P1080);
        assert_eq!(Quality::best_for((3440, 1440)), P1440);
        assert_eq!(Quality::best_for((3840, 2160)), P1440);
        assert_eq!(Quality::best_for((1366, 768)), P720);
    }
}
