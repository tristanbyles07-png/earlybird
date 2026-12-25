//! Pictures from a camera, for whoever wants to show themselves instead of a screen.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{GUID, HSTRING, PWSTR};

use crate::mf::{Media, pair, sample_bytes, video_type};
use crate::sources::Source;

/// How long a camera gets for its first picture. Some take a while to wake up.
const WAKING: Duration = Duration::from_secs(6);
/// One that was just let go of may not be free yet.
const FREEING: Duration = Duration::from_secs(2);
/// Larger pictures than this are not asked for: cameras make fewer of them a second, and faces need no more.
const LARGEST: (u32, u32) = (1920, 1080);
const SMOOTH: f64 = 24.;
const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// Its pixels are blue, green, red and alpha, from the top down.
pub(crate) struct Still {
    pub size: (u32, u32),
    pub pixels: Vec<u8>,
}

#[derive(Default)]
struct State {
    newest: Option<Arc<Still>>,
    /// How many there have been.
    count: u64,
    ended: Option<String>,
    unwanted: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A camera that is on. It is off again once nobody has this any more. Everyone who looks at the same camera gets the
/// same one of these, as most cameras serve one at a time.
pub(crate) struct Camera(Arc<Shared>);

impl Drop for Camera {
    fn drop(&mut self) {
        self.0.lock().unwanted = true;
    }
}

impl Camera {
    pub fn open(id: &str) -> Result<Arc<Self>> {
        static ON: Mutex<Vec<(String, Weak<Camera>)>> = Mutex::new(Vec::new());
        let camera = {
            let mut on = ON.lock().unwrap_or_else(PoisonError::into_inner);
            on.retain(|(_, camera)| camera.strong_count() > 0);
            match on.iter().find(|(one, _)| one == id).and_then(|(_, camera)| camera.upgrade()) {
                Some(camera) => camera,
                None => {
                    let camera = Arc::new(Self::turn_on(id)?);
                    on.push((id.to_owned(), Arc::downgrade(&camera)));
                    camera
                }
            }
        };
        let deadline = Instant::now() + WAKING;
        while camera.newest(0).is_none() {
            if let Some(why) = camera.ended() {
                bail!(why);
            }
            ensure!(Instant::now() < deadline, "the camera sends no picture");
            camera.wait(0, Duration::from_millis(100));
        }
        Ok(camera)
    }

    fn turn_on(id: &str) -> Result<Self> {
        let shared = Arc::new(Shared::default());
        let (id, seen) = (id.to_owned(), shared.clone());
        std::thread::Builder::new().name("earlybird-camera".into()).spawn(move || {
            let why = match watch(&id, &seen) {
                Ok(()) => "it was turned off".into(),
                Err(error) => format!("{error:#}"),
            };
            seen.lock().ended = Some(why);
            seen.changed.notify_all();
        })?;
        Ok(Self(shared))
    }

    /// The newest picture and its number, if there has been one since the one with this number.
    pub fn newest(&self, since: u64) -> Option<(Arc<Still>, u64)> {
        let state = self.0.lock();
        state.newest.clone().filter(|_| state.count > since).map(|still| (still, state.count))
    }

    /// Why there will be no more.
    pub fn ended(&self) -> Option<String> {
        self.0.lock().ended.clone()
    }

    /// Until there is one after the one with this number, though no longer than this.
    pub fn wait(&self, since: u64, patience: Duration) {
        let nothing = |state: &mut State| state.count <= since && state.ended.is_none();
        drop(self.0.changed.wait_timeout_while(self.0.lock(), patience, nothing));
    }
}

/// Finds the cameras there are, without turning any on. That takes a moment, so they are sent.
pub fn cameras(found: async_channel::Sender<Vec<Source>>) -> Result<()> {
    std::thread::Builder::new().name("earlybird-cameras".into()).spawn(move || {
        if let Ok(cameras) = list() {
            let _ = found.try_send(cameras);
        }
    })?;
    Ok(())
}

fn list() -> Result<Vec<Source>> {
    let _media = Media::start()?;
    let mut cameras = Vec::new();
    // SAFETY: Windows hands over an array of `count` that is ours to free, each of which is taken out of it once.
    unsafe {
        let (mut devices, mut count) = (std::ptr::null_mut(), 0);
        MFEnumDeviceSources(&looking_for_cameras()?, &mut devices, &mut count)?;
        for n in 0..count as usize {
            let Some(device) = (*devices.add(n)).take() else { continue };
            let name = text_of(&device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME);
            let id = text_of(&device, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK);
            if let Ok((name, id)) = name.and_then(|name| Ok((name, id?))) {
                cameras.push(Source::Camera { id, name });
            }
        }
        CoTaskMemFree(Some(devices.cast()));
    }
    Ok(cameras)
}

fn looking_for_cameras() -> Result<IMFAttributes> {
    let mut attributes = None;
    // SAFETY: fills in what it is given.
    unsafe {
        MFCreateAttributes(&mut attributes, 2)?;
        let attributes = attributes.context("Windows made no attributes")?;
        attributes.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        Ok(attributes)
    }
}

fn text_of(device: &IMFActivate, what: &GUID) -> Result<String> {
    let (mut text, mut length) = (PWSTR::null(), 0);
    // SAFETY: the text is ours to free, which happens once it has been copied.
    unsafe {
        device.GetAllocatedString(what, &mut text, &mut length)?;
        let copy = text.to_string();
        CoTaskMemFree(Some(text.0.cast()));
        Ok(copy?)
    }
}

fn device(id: &str) -> Result<IMFMediaSource> {
    #[cfg(test)]
    if let Some(path) = id.strip_prefix("file:") {
        return tests::film(path);
    }
    let attributes = looking_for_cameras()?;
    // SAFETY: the attributes live through the call.
    unsafe {
        attributes.SetString(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &HSTRING::from(id))?;
        Ok(MFCreateDeviceSource(&attributes)?)
    }
}

/// Takes pictures until nobody wants them.
fn watch(id: &str, shared: &Shared) -> Result<()> {
    let _media = Media::start()?;
    let deadline = Instant::now() + FREEING;
    let (source, reader) = loop {
        match start(id) {
            Ok(started) => break started,
            Err(error) if error.downcast_ref::<windows::core::Error>().is_some_and(|e| e.code() == E_ACCESSDENIED) => {
                bail!("Windows does not let desktop apps use the camera (Settings, Privacy & security, Camera)")
            }
            Err(error) if Instant::now() >= deadline || shared.lock().unwanted => {
                return Err(error.context("the camera does not start; another program may be using it"));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    };
    let result = take_pictures(&reader, shared);
    drop(reader);
    // SAFETY: nothing uses it any more. This is what turns the light off.
    let _ = unsafe { source.Shutdown() };
    result
}

fn start(id: &str) -> Result<(IMFMediaSource, IMFSourceReader)> {
    let source = device(id)?;
    let reader = reader(&source);
    if reader.is_err() {
        // SAFETY: nothing uses it any more.
        let _ = unsafe { source.Shutdown() };
    }
    Ok((source, reader?))
}

fn reader(source: &IMFMediaSource) -> Result<IMFSourceReader> {
    let mut attributes = None;
    // SAFETY: plain calls on what was just made.
    unsafe {
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.context("Windows made no attributes")?;
        // Has it turn whatever the camera sends into plain colours.
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromMediaSource(source, &attributes)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(STREAM, true)?;
        let mut kinds = Vec::new();
        while let Ok(kind) = reader.GetNativeMediaType(STREAM, kinds.len() as u32) {
            let size = halves(kind.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
            let (frames, seconds) = halves(kind.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
            kinds.push((size, f64::from(frames) / f64::from(seconds.max(1))));
        }
        let wanted = video_type(&MFVideoFormat_RGB32)?;
        if let Some(best) = best(&kinds) {
            let native = reader.GetNativeMediaType(STREAM, best as u32)?;
            reader.SetCurrentMediaType(STREAM, None, &native)?;
            let (width, height) = kinds[best].0;
            wanted.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
        }
        reader.SetCurrentMediaType(STREAM, None, &wanted).context("its pictures cannot be read")?;
        Ok(reader)
    }
}

fn halves(pair: u64) -> (u32, u32) {
    ((pair >> 32) as u32, pair as u32)
}

/// Which of these sizes and rates to ask for: the largest that is smooth, and not needlessly large.
fn best(kinds: &[((u32, u32), f64)]) -> Option<usize> {
    let worth = |((width, height), rate): ((u32, u32), f64)| {
        let fits = width <= LARGEST.0 && height <= LARGEST.1;
        // Too large is better than nothing, and then the smallest of those.
        let area = i64::from(width) * i64::from(height);
        (fits, rate >= SMOOTH, if fits { area } else { -area }, rate.min(60.) as u32)
    };
    let real = kinds.iter().enumerate().filter(|(_, ((width, height), _))| *width > 0 && *height > 0);
    // The first of those that are as good: cameras name the kind that costs least first.
    real.rev().max_by_key(|(_, kind)| worth(**kind)).map(|(n, _)| n)
}

fn take_pictures(reader: &IMFSourceReader, shared: &Shared) -> Result<()> {
    let mut layout = layout(reader)?;
    while !shared.lock().unwanted {
        let (mut flags, mut sample) = (0, None);
        // SAFETY: fills in what it is given.
        unsafe { reader.ReadSample(STREAM, 0, None, Some(&mut flags), None, Some(&mut sample)) }
            .map_err(|_| anyhow!("the camera is gone"))?;
        ensure!(
            flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 == 0,
            "the camera is gone"
        );
        if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
            layout = self::layout(reader)?;
        }
        let Some(sample) = sample else { continue };
        let ((width, height), stride) = layout;
        let pixels = sample_bytes(&sample, |data| upright(data, (width, height), stride))?;
        let still = Arc::new(Still { size: (width, height), pixels: pixels.context("a picture of an odd size")? });
        let mut state = shared.lock();
        state.newest = Some(still);
        state.count += 1;
        drop(state);
        shared.changed.notify_all();
        #[cfg(test)]
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// The size of its pictures, and how many bytes further the row below is: fewer than none if they are upside down.
fn layout(reader: &IMFSourceReader) -> Result<((u32, u32), i32)> {
    // SAFETY: plain calls on a reader that is there.
    unsafe {
        let kind = reader.GetCurrentMediaType(STREAM)?;
        let size = halves(kind.GetUINT64(&MF_MT_FRAME_SIZE)?);
        ensure!((1..=8192).contains(&size.0) && (1..=8192).contains(&size.1), "a picture of an unexpected size");
        let stride = match kind.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
            Ok(stride) => stride as i32,
            Err(_) => MFGetStrideForBitmapInfoHeader(MFVideoFormat_RGB32.data1, size.0)?,
        };
        Ok((size, stride))
    }
}

/// A picture without gaps, from the top down, that nothing shines through.
fn upright(data: &[u8], (width, height): (u32, u32), stride: i32) -> Option<Vec<u8>> {
    let (row, apart) = (width as usize * 4, stride.unsigned_abs() as usize);
    if apart < row || data.len() < apart * (height as usize - 1) + row {
        return None;
    }
    let mut pixels = Vec::with_capacity(row * height as usize);
    for n in 0..height as usize {
        let n = if stride < 0 { height as usize - 1 - n } else { n };
        pixels.extend_from_slice(&data[n * apart..n * apart + row]);
    }
    pixels.iter_mut().skip(3).step_by(4).for_each(|alpha| *alpha = 255);
    Some(pixels)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use super::*;
    use crate::mf::memory_sample;

    pub fn film(path: &str) -> Result<IMFMediaSource> {
        use windows::core::Interface;
        let mut kind = MF_OBJECT_TYPE::default();
        let mut source = None;
        // SAFETY: fills in what it is given.
        unsafe {
            let resolver = MFCreateSourceResolver()?;
            let how = MF_RESOLUTION_MEDIASOURCE.0 as u32;
            resolver.CreateObjectFromURL(&HSTRING::from(path), how, None, &mut kind, &mut source)?;
        }
        Ok(source.context("no source")?.cast()?)
    }

    /// Two seconds of a picture with red on the left and blue on the right, and a white bar along the top.
    pub fn write_film(path: &Path, (width, height): (u32, u32)) -> Result<()> {
        let _media = Media::start()?;
        // SAFETY: plain calls on what was just made.
        unsafe {
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, None)?;
            let kind = |format| -> Result<IMFMediaType> {
                let kind = video_type(format)?;
                kind.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
                kind.SetUINT64(&MF_MT_FRAME_RATE, pair(30, 1))?;
                kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                Ok(kind)
            };
            let out = kind(&MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, 4_000_000)?;
            let stream = writer.AddStream(&out)?;
            let from = kind(&MFVideoFormat_RGB32)?;
            from.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
            writer.SetInputMediaType(stream, &from, None)?;
            writer.BeginWriting()?;
            for n in 0..60 {
                let sample = memory_sample((width * height * 4) as usize, |data| {
                    for (at, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let (x, y) = (at as u32 % width, at as u32 / width);
                        let colour = if y < height / 4 {
                            [255, 255, 255, 255]
                        } else if x < width / 2 {
                            [0, 0, 255, 255]
                        } else {
                            [255, 0, 0, 255]
                        };
                        pixel.copy_from_slice(&colour);
                    }
                })?;
                sample.SetSampleTime(n * 333_333)?;
                sample.SetSampleDuration(333_333)?;
                writer.WriteSample(stream, &sample)?;
            }
            writer.Finalize()?;
        }
        Ok(())
    }

    #[test]
    fn the_largest_smooth_size_is_asked_for() {
        let small = ((640, 480), 30.);
        let kinds = [small, ((1920, 1080), 5.), ((1280, 720), 30.), ((1280, 720), 30.), ((3840, 2160), 30.)];
        assert_eq!(best(&kinds), Some(2), "smooth before sharp, and the first of two that are the same");
        assert_eq!(best(&[small, ((1920, 1080), 30.)]), Some(1));
        assert_eq!(best(&[((3840, 2160), 30.), ((2560, 1440), 30.)]), Some(1), "too large, but it is all there is");
        assert_eq!(best(&[((0, 0), 0.)]), None);
        assert_eq!(best(&[]), None);
    }

    #[test]
    fn pictures_come_out_upright_and_without_gaps() {
        // Two rows of one pixel, eight bytes apart.
        let data = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0];
        assert_eq!(upright(&data, (1, 2), 8), Some(vec![1, 2, 3, 255, 4, 5, 6, 255]));
        assert_eq!(upright(&data, (1, 2), -8), Some(vec![4, 5, 6, 255, 1, 2, 3, 255]));
        assert_eq!(upright(&data[..11], (1, 2), 8), None);
        assert_eq!(upright(&data, (4, 1), 8), None);
    }

    /// Needs no graphics card, unlike a preview or a share of it.
    #[test]
    fn a_camera_sends_its_pictures_until_it_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let film = folder.path().join("alone.mp4");
        write_film(&film, (640, 480)).unwrap();
        let camera = Camera::open(&format!("file:{}", film.display())).unwrap();
        let (still, count) = camera.newest(0).unwrap();
        assert_eq!((still.size, still.pixels.len()), ((640, 480), 640 * 480 * 4));
        for ((x, y), colour) in [((160, 360), [0, 0, 255]), ((480, 360), [255, 0, 0]), ((320, 40), [255; 3])] {
            let pixel = &still.pixels[(y * 640 + x) * 4..][..3];
            assert!(pixel.iter().zip(colour).all(|(is, was)| is.abs_diff(was) <= 12), "at {x},{y}: {pixel:?}");
        }
        camera.wait(count, Duration::from_secs(2));
        assert!(camera.newest(count).is_some(), "there is only one");
        let deadline = Instant::now() + Duration::from_secs(10);
        while camera.ended().is_none() {
            assert!(Instant::now() < deadline, "still going");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(camera.ended().unwrap(), "the camera is gone");
    }

    #[test]
    fn a_camera_that_is_not_there_says_so() {
        let error = Camera::open("nothing").err().unwrap().to_string();
        // On a PC that keeps programs from cameras, such as GitHub's, that is what one has to know.
        let told = ["the camera does not start", "Windows does not let desktop apps use the camera"];
        assert!(told.iter().any(|why| error.contains(why)), "{error}");
        // Looking for them turns none on, and works without any.
        list().unwrap();
    }
}
