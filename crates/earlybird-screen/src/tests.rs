//! Encoding and decoding made-up pictures on this PC's graphics card. Nothing on the screen is captured.

use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12};
use windows::Win32::Graphics::Gdi::{ClientToScreen, CreateSolidBrush};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, MSG, PostMessageW,
    PostThreadMessageW, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, WM_CLOSE, WM_QUIT, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_POPUP,
};
use windows::core::w;

use crate::d3d::{Colour, Converter, Gpu};
use crate::decoder::Decoder;
use crate::encoder::{Encoder, EncoderSettings, nal_types};
use crate::mf::Media;
use crate::pattern::{BARS, Pattern};
use crate::sound::{Sound, Tap};
use crate::{Share, ShareSettings, Source, VideoFrame, Viewer, sources};

mod load;

fn whole(width: u32, height: u32) -> RECT {
    RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 }
}

/// Encodes `count` pictures of the pattern, asking for a key frame at `key_at`.
fn encode(gpu: &Gpu, encoder: &mut Encoder, size: (u32, u32), count: u64, key_at: Option<u64>) -> Vec<VideoFrame> {
    let (width, height) = size;
    let mut pattern = Pattern::new(width, height);
    let screen = gpu.texture(width, height, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    let pictures: Vec<_> = (0..4).map(|_| gpu.texture(width, height, DXGI_FORMAT_NV12).unwrap()).collect();
    let converter = Converter::new(gpu, size, Colour::Rgb, size, Colour::Video).unwrap();
    let mut frames = Vec::new();
    for index in 0..count {
        pattern.draw(index);
        unsafe { gpu.context.UpdateSubresource(&screen, 0, None, pattern.pixels.as_ptr().cast(), width * 4, 0) };
        let picture = &pictures[index as usize % pictures.len()];
        converter.draw(gpu, &screen, 0, whole(width, height), picture).unwrap();
        let time_us = index * 16_667;
        frames.extend(encoder.encode(gpu, picture, time_us, key_at == Some(index)).unwrap());
    }
    frames.extend(encoder.collect().unwrap());
    frames
}

/// Decodes the frames and returns the last picture as blue-green-red-alpha pixels.
fn decode(gpu: &Gpu, frames: &[VideoFrame]) -> ((u32, u32), Vec<u8>) {
    let mut decoder = Decoder::new(gpu).unwrap();
    let mut pictures = 0;
    for frame in frames {
        if decoder.decode(gpu, &frame.data, frame.time_us).unwrap() {
            pictures += 1;
        }
    }
    assert!(pictures + 2 >= frames.len(), "only {pictures} of {} frames decoded", frames.len());
    let picture = decoder.picture().expect("a picture");
    let (width, height) = picture.size();
    let shown = gpu.texture(width, height, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    let mut stored = Default::default();
    unsafe { picture.texture.GetDesc(&mut stored) };
    let converter =
        Converter::new(gpu, (stored.Width, stored.Height), Colour::Video, (width, height), Colour::Rgb).unwrap();
    converter.draw(gpu, picture.texture, 0, picture.visible, &shown).unwrap();
    let pixels = gpu
        .read(&shown, |data, pitch| {
            (0..height as usize)
                .flat_map(|row| unsafe { std::slice::from_raw_parts(data.add(row * pitch), width as usize * 4) })
                .copied()
                .collect()
        })
        .unwrap();
    ((width, height), pixels)
}

fn assert_pixel(pixels: &[u8], width: u32, (x, y): (u32, u32), colour: [u8; 3]) {
    let at = ((y * width + x) * 4) as usize;
    let pixel = &pixels[at..at + 3];
    for channel in 0..3 {
        let difference = i32::from(pixel[channel]) - i32::from(colour[channel]);
        assert!(difference.abs() <= 12, "at {x},{y}: got {pixel:?}, expected {colour:?}");
    }
}

/// Decodes the frames and checks that the last picture has the pattern's bars in the right places.
fn check_colours(gpu: &Gpu, frames: &[VideoFrame], size: (u32, u32)) {
    let (decoded, pixels) = decode(gpu, frames);
    assert_eq!(decoded, size);
    for (bar, colour) in BARS.iter().enumerate() {
        assert_pixel(&pixels, size.0, (bar as u32 * size.0 / 8 + size.0 / 16, size.1 * 3 / 4), *colour);
    }
}

/// Takes what a share sends for `time`.
fn receive(frames: &async_channel::Receiver<Arc<VideoFrame>>, time: Duration) -> Vec<VideoFrame> {
    let until = Instant::now() + time;
    let mut received = Vec::new();
    while Instant::now() < until {
        match frames.try_recv() {
            Ok(frame) => received.push((*frame).clone()),
            Err(_) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    received
}

#[test]
fn a_shared_test_pattern_arrives_at_sixty_frames_a_second() {
    let (sender, frames) = async_channel::bounded(64);
    let share = Share::start(Source::Pattern, ShareSettings { fps: 60, bitrate: 6_000_000 }, sender, None).unwrap();
    let first = receive(&frames, Duration::from_millis(1500));
    share.request_key_frame();
    let later = receive(&frames, Duration::from_millis(700));
    let stats = share.stats();
    println!("{stats:?}; {} then {} frames", first.len(), later.len());
    assert!(share.problem().is_none());
    assert!((75..=95).contains(&first.len()), "{} frames in 1.5 s", first.len());
    assert!(first[0].key);
    assert!(later.iter().take(5).any(|frame| frame.key), "no key frame soon after asking for one");
    assert_eq!((stats.width, stats.height), (1280, 720));
    assert!((55..=65).contains(&stats.fps), "{} frames a second", stats.fps);
    drop(share);
    let _media = Media::start().unwrap();
    let gpu = Gpu::new().unwrap();
    check_colours(&gpu, &[first, later].concat(), (1280, 720));
}

/// A plain window of one colour, made only for the capture test, so nothing of the user's is captured.
struct TestWindow {
    handle: isize,
    thread_id: u32,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl TestWindow {
    /// `colour` is 0x00BBGGRR.
    fn open(colour: u32) -> Self {
        unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(window, message, w, l) }
        }
        let (send, receive) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(handle),
                lpszClassName: w!("EarlybirdCaptureTest"),
                hbrBackground: CreateSolidBrush(COLORREF(colour)),
                ..Default::default()
            };
            RegisterClassW(&class);
            let window = CreateWindowExW(
                WS_EX_NOACTIVATE,
                class.lpszClassName,
                w!("Earlybird capture test"),
                WS_POPUP,
                40,
                40,
                640,
                360,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            send.send((window.0 as isize, GetCurrentThreadId())).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
        });
        let (handle, thread_id) = receive.recv().unwrap();
        Self { handle, thread_id, thread: Some(thread) }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[test]
#[ignore = "opens a window on the desktop and captures it"]
fn a_window_is_captured() {
    // Orange: blue 0, green 128, red 255.
    let window = TestWindow::open(0x0000_80ff);
    let source = Source::Window { handle: window.handle, title: "test".into(), minimized: false };
    let (sender, frames) = async_channel::bounded(64);
    let share = Share::start(source, ShareSettings { fps: 60, bitrate: 6_000_000 }, sender, None).unwrap();
    // A still window sends one picture straight away and then one a second.
    let received = receive(&frames, Duration::from_millis(2500));
    println!("{:?}; {} frames", share.stats(), received.len());
    assert!(share.problem().is_none(), "{:?}", share.problem());
    assert!((2..=30).contains(&received.len()), "{} frames", received.len());
    {
        let _media = Media::start().unwrap();
        let gpu = Gpu::new().unwrap();
        let ((width, height), pixels) = decode(&gpu, &received);
        println!("captured at {width}×{height}");
        assert!(width >= 640 && height >= 360);
        assert_pixel(&pixels, width, (width / 2, height / 2), [0, 128, 255]);
        assert_pixel(&pixels, width, (width / 8, height / 8), [0, 128, 255]);
    }
    // Closing the window ends the share, saying why.
    drop(window);
    std::thread::sleep(Duration::from_millis(300));
    assert!(share.problem().is_some_and(|problem| problem.contains("closed")), "{:?}", share.problem());
}

#[test]
#[ignore = "opens windows on the desktop and captures one of them"]
fn the_viewer_window_shows_the_stream() {
    let settings = ShareSettings { fps: 60, bitrate: 6_000_000 };
    let (sender, frames) = async_channel::bounded(64);
    let pattern = Share::start(Source::Pattern, settings, sender, None).unwrap();
    let viewer = Viewer::open("Test stream".into(), frames, false).unwrap();
    std::thread::sleep(Duration::from_millis(2300));
    let stats = viewer.stats();
    println!("{stats:?}");
    assert!(!viewer.closed(), "{:?}", viewer.problem());
    assert_eq!((stats.width, stats.height), (1280, 720));
    assert!((55..=65).contains(&stats.fps), "{} frames a second shown", stats.fps);

    // Capture the viewer's own window and look for the bars in it.
    let window = HWND(viewer.window() as *mut _);
    let (origin, client, bounds) = unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut origin = POINT::default();
        assert!(ClientToScreen(window, &mut origin).as_bool());
        let mut client = RECT::default();
        GetClientRect(window, &mut client).unwrap();
        let mut bounds = RECT::default();
        let size = size_of::<RECT>() as u32;
        DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut bounds).cast(), size).unwrap();
        (origin, client, bounds)
    };
    let source = Source::Window { handle: window.0 as isize, title: "viewer".into(), minimized: false };
    let (sender, captured) = async_channel::bounded(256);
    let again = Share::start(source, settings, sender, None).unwrap();
    let received = receive(&captured, Duration::from_millis(1500));
    assert!(again.problem().is_none(), "{:?}", again.problem());
    drop(again);
    {
        let _media = Media::start().unwrap();
        let gpu = Gpu::new().unwrap();
        let ((width, height), pixels) = decode(&gpu, &received);
        println!("viewer window captured at {width}×{height}, client {}×{}", client.right, client.bottom);
        // Where the 16:9 picture sits inside the window, then inside the captured image.
        let placed = crate::d3d::fit((1280, 720), (client.right as u32, client.bottom as u32));
        let scale = f64::from(width) / f64::from(bounds.right - bounds.left);
        for (bar, colour) in BARS.iter().enumerate() {
            let across = placed.right - placed.left;
            let x = placed.left + bar as i32 * across / 8 + across / 16;
            let y = placed.top + (placed.bottom - placed.top) * 3 / 4;
            let x = (f64::from(origin.x - bounds.left + x) * scale) as u32;
            let y = (f64::from(origin.y - bounds.top + y) * scale) as u32;
            assert_pixel(&pixels, width, (x, y), *colour);
        }
    }

    // Closing the window is noticed.
    unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
    std::thread::sleep(Duration::from_millis(300));
    assert!(viewer.closed());
    drop(pattern);
}

/// The screens and windows are listed; only their number is printed, not their titles.
#[test]
fn screens_and_windows_are_listed() {
    let found = sources();
    let screens = found.iter().filter(|source| matches!(source, Source::Screen { .. })).count();
    assert!(screens >= 1);
    assert!(matches!(found[0], Source::Screen { main: true, .. }), "the main screen comes first");
    println!("{screens} screens, {} windows", found.len() - screens);
}

#[test]
fn the_graphics_card_encodes_pictures_that_decode_to_the_same_colours() {
    let _media = Media::start().unwrap();
    let gpu = Gpu::new().unwrap();
    let size = (1280, 720);
    let settings = EncoderSettings { width: size.0, height: size.1, fps: 60, bitrate: 6_000_000 };
    let mut encoder = Encoder::new(&gpu, settings).unwrap();
    println!("encoder: {} (hardware: {})", encoder.name, encoder.hardware);
    let frames = encode(&gpu, &mut encoder, size, 60, Some(30));
    assert!(frames.len() >= 59, "{} frames came out of 60", frames.len());
    let first = &frames[0];
    assert!(first.key);
    assert!(nal_types(&first.data).contains(&7), "the first frame has no parameter sets");
    // The key frame asked for half way arrives, with its parameter sets.
    let asked = frames.iter().find(|frame| frame.time_us == 30 * 16_667).expect("frame 30");
    assert!(asked.key, "asking for a key frame did nothing");
    assert!(nal_types(&asked.data).contains(&7));
    check_colours(&gpu, &frames, size);
    // A viewer who joins half way can start at that key frame.
    let start = frames.iter().position(|frame| frame.time_us == asked.time_us).unwrap();
    check_colours(&gpu, &frames[start..], size);
}

#[test]
fn encoders_are_handed_back_when_dropped() {
    let _media = Media::start().unwrap();
    let gpu = Gpu::new().unwrap();
    let size = (640, 360);
    let settings = EncoderSettings { width: size.0, height: size.1, fps: 60, bitrate: 2_000_000 };
    if !Encoder::new(&gpu, settings).unwrap().hardware {
        return;
    }
    // More than a graphics card runs at once, as a window resized again and again would need.
    for round in 0..20 {
        let mut encoder = Encoder::new(&gpu, settings).unwrap();
        assert!(encoder.hardware, "fell back to software on round {round}");
        assert!(!encode(&gpu, &mut encoder, size, 3, None).is_empty());
    }
}

#[test]
fn the_software_encoder_works_too() {
    let _media = Media::start().unwrap();
    let gpu = Gpu::new().unwrap();
    let size = (640, 360);
    let settings = EncoderSettings { width: size.0, height: size.1, fps: 30, bitrate: 2_000_000 };
    let mut encoder = Encoder::software(settings).unwrap();
    let frames = encode(&gpu, &mut encoder, size, 20, None);
    assert!(!frames.is_empty() && frames[0].key);
    check_colours(&gpu, &frames, size);
}

#[test]
fn full_hd_keeps_up_with_sixty_frames_a_second() {
    let _media = Media::start().unwrap();
    let gpu = Gpu::new().unwrap();
    let size = (1920, 1080);
    let settings = EncoderSettings { width: size.0, height: size.1, fps: 60, bitrate: 8_000_000 };
    let mut encoder = Encoder::new(&gpu, settings).unwrap();
    if !encoder.hardware {
        return; // The software encoder may not manage 1080p60, and that is expected.
    }
    let count = 240;
    let started = Instant::now();
    let frames = encode(&gpu, &mut encoder, size, count, None);
    let encoding = started.elapsed();
    let bytes: usize = frames.iter().map(|frame| frame.data.len()).sum();
    let mut decoder = Decoder::new(&gpu).unwrap();
    let started = Instant::now();
    for frame in &frames {
        decoder.decode(&gpu, &frame.data, frame.time_us).unwrap();
    }
    let decoding = started.elapsed();
    println!(
        "{}: {} frames encoded in {encoding:?} (with drawing), decoded in {decoding:?}; {:.1} Mbit/s at 60 fps",
        encoder.name,
        frames.len(),
        bytes as f64 * 8.0 / (frames.len() as f64 / 60.0) / 1e6,
    );
    assert!(encoding.as_secs_f64() < count as f64 / 60.0, "encoding is slower than 60 frames a second");
    assert!(decoding.as_secs_f64() < count as f64 / 60.0, "decoding is slower than 60 frames a second");
}

/// The loudness of the sound arriving for `time`, and how many moments of it came.
fn listen(chunks: &async_channel::Receiver<Vec<f32>>, time: Duration) -> (f32, usize) {
    let until = Instant::now() + time;
    let (mut sum, mut moments) = (0.0f32, 0);
    while Instant::now() < until {
        match chunks.try_recv() {
            Ok(samples) => {
                sum += samples.iter().map(|sample| sample * sample).sum::<f32>();
                moments += samples.len() / 2;
            }
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    }
    ((sum / (2 * moments).max(1) as f32).sqrt(), moments)
}

#[test]
fn the_test_pattern_comes_with_a_tone() {
    let (sender, chunks) = async_channel::bounded(64);
    let sound = Sound::start(Tap::Tone, sender).unwrap();
    let (loudness, moments) = listen(&chunks, Duration::from_millis(500));
    assert!((20_000..=26_000).contains(&moments), "{moments} moments in half a second");
    assert!((0.06..0.08).contains(&loudness), "loudness {loudness}");
    assert_eq!(sound.problem(), None);
}

/// Plays a quiet tone into a virtual speaker nobody hears, and captures only this test's own sound.
#[test]
#[ignore = "plays a quiet tone into a virtual speaker (Steam Streaming Speakers) and captures this program only"]
fn this_programs_sound_is_captured() {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    let speakers = cpal::default_host().output_devices().unwrap().find(|device| {
        device.description().is_ok_and(|description| description.name().contains("Steam Streaming Speakers"))
    });
    let Some(speakers) = speakers else {
        println!("no virtual speaker here; not testing, so nothing is played aloud");
        return;
    };
    let supported = speakers.default_output_config().unwrap();
    assert_eq!(supported.sample_format(), cpal::SampleFormat::F32);
    let config = supported.config();
    let (channels, rate) = (usize::from(config.channels), config.sample_rate);
    let mut moment = 0u64;
    let playing = speakers
        .build_output_stream::<f32, _, _>(
            config,
            move |data, _| {
                for frame in data.chunks_mut(channels) {
                    let turns = (moment as f64 * 440.0 / f64::from(rate)).fract() as f32;
                    frame.fill((turns * std::f32::consts::TAU).sin() * 0.2);
                    moment += 1;
                }
            },
            |error| eprintln!("{error}"),
            None,
        )
        .unwrap();
    playing.play().unwrap();

    let (sender, chunks) = async_channel::bounded(256);
    let sound = Sound::start(Tap::Only(std::process::id()), sender).unwrap();
    let (loudness, moments) = listen(&chunks, Duration::from_millis(1500));
    println!("{moments} moments at loudness {loudness:.3}");
    assert_eq!(sound.problem(), None);
    assert!(moments > 48_000, "only {moments} moments in 1.5 s");
    // A 0.2 tone has a loudness of 0.14; the virtual speaker's volume may change it.
    assert!(loudness > 0.01, "nothing was heard: {loudness}");
    drop(playing);
}
