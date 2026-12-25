//! Encoding and decoding made-up pictures on this PC's graphics card. Nothing on the screen is captured.

use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, IsWindow, MSG, PostMessageW,
    PostThreadMessageW, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, WM_CLOSE, WM_QUIT, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::d3d::{Colour, Converter, Gpu};
use crate::decoder::Decoder;
use crate::encoder::{Encoder, EncoderSettings, nal_types};
use crate::mf::Media;
use crate::pattern::{BARS, Pattern};
use crate::programs::{self, Programs, Tap, Wanted};
use crate::share::With;
use crate::sound::Sound;
use crate::{Eased, Preview, Quality, Share, ShareSettings, Source, VideoFrame, Viewer, glimpses, sources};

mod load;
mod quality;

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
    let share =
        Share::start(Source::Pattern, ShareSettings { fps: 60, quality: Quality::P1080 }, sender, None).unwrap();
    let first = receive(&frames, Duration::from_millis(1500));
    share.control().request_key_frame();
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

/// A plain window of one colour, made only for the capture tests, so nothing of the user's is captured.
struct TestWindow {
    handle: isize,
    thread_id: u32,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl TestWindow {
    /// `colour` is 0x00BBGGRR.
    fn open(colour: u32) -> Self {
        Self::open_at(colour, RECT { left: 40, top: 40, right: 680, bottom: 400 }, false)
    }

    /// In `place`, which is in real pixels, and in front of every other window if `on_top`.
    fn open_at(colour: u32, place: RECT, on_top: bool) -> Self {
        unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(window, message, w, l) }
        }
        let (send, receive) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            // A class has one colour.
            let name = HSTRING::from(format!("EarlybirdCaptureTest{colour:x}"));
            let class = WNDCLASSW {
                lpfnWndProc: Some(handle),
                lpszClassName: PCWSTR(name.as_ptr()),
                hbrBackground: CreateSolidBrush(COLORREF(colour)),
                ..Default::default()
            };
            RegisterClassW(&class);
            let window = CreateWindowExW(
                if on_top { WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST } else { WS_EX_NOACTIVATE },
                class.lpszClassName,
                w!("Earlybird capture test"),
                WS_POPUP,
                place.left,
                place.top,
                place.right - place.left,
                place.bottom - place.top,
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
    let share = Share::start(source, ShareSettings { fps: 60, quality: Quality::P1080 }, sender, None).unwrap();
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
fn the_test_pattern_can_be_previewed() {
    let (sender, pictures) = async_channel::bounded(1);
    let preview = Preview::start(Source::Pattern, (640, 400), 15, sender).unwrap();
    pictures.recv_blocking().unwrap().unwrap();
    let started = Instant::now();
    let mut count = 0;
    while started.elapsed() < Duration::from_secs(1) {
        let picture = pictures.recv_blocking().unwrap().unwrap();
        count += 1;
        // As large as fits, in its own shape.
        assert_eq!((picture.width, picture.height, picture.pixels.len()), (640, 360, 640 * 360 * 4));
        for (bar, colour) in BARS.iter().enumerate() {
            assert_pixel(&picture.pixels, 640, (bar as u32 * 80 + 40, 270), *colour);
        }
    }
    assert!((10..=18).contains(&count), "{count} pictures in a second");
    // Dropping it ends the thread, which closes the channel.
    drop(preview);
    let deadline = Instant::now() + Duration::from_secs(2);
    while !pictures.is_closed() {
        while pictures.try_recv().is_ok() {}
        assert!(Instant::now() < deadline, "still going");
        std::thread::sleep(Duration::from_millis(5));
    }

    let (sender, found) = async_channel::unbounded();
    glimpses(vec![Source::Pattern, Source::Pattern], (192, 108), sender).unwrap();
    for place in 0..2 {
        let (at, picture) = found.recv_blocking().unwrap();
        assert_eq!((at, picture.width, picture.height), (place, 192, 108));
        assert_pixel(&picture.pixels, 192, (12 + 3 * 24, 80), BARS[3]);
    }
    assert!(found.recv_blocking().is_err());
}

#[test]
fn a_camera_is_shared_and_seen_in_a_preview() {
    let folder = tempfile::tempdir().unwrap();
    let film = folder.path().join("camera.mp4");
    crate::camera::tests::write_film(&film, (640, 480)).unwrap();
    let source = Source::Camera { id: format!("file:{}", film.display()), name: "Camera".into() };
    // Both at once, as when we go live: most cameras could not be opened twice.
    let (sender, pictures) = async_channel::bounded(1);
    let _preview = Preview::start(source.clone(), (320, 240), 15, sender).unwrap();
    let picture = pictures.recv_blocking().unwrap().unwrap();
    assert_eq!((picture.width, picture.height), (320, 240));
    let (red, blue, white) = ([0, 0, 255], [255, 0, 0], [255, 255, 255]);
    for (at, colour) in [((80, 180), red), ((240, 180), blue), ((80, 20), white), ((240, 20), white)] {
        assert_pixel(&picture.pixels, 320, at, colour);
    }
    let (sender, frames) = async_channel::bounded(64);
    let (sound, heard) = async_channel::unbounded();
    let settings = ShareSettings { fps: 30, quality: Quality::P1080 };
    let share = Share::start(source, settings, sender, Some(sound)).unwrap();
    let received = receive(&frames, Duration::from_millis(500));
    assert!(received.len() > 5, "{} frames", received.len());
    assert!(heard.is_closed() && share.sound_problem().is_none(), "a camera has no sound");
    {
        let _media = Media::start().unwrap();
        let gpu = Gpu::new().unwrap();
        let ((width, height), pixels) = decode(&gpu, &received);
        assert_eq!((width, height), (640, 480));
        for (at, colour) in [((160, 360), red), ((480, 360), blue), ((320, 40), white)] {
            assert_pixel(&pixels, width, at, colour);
        }
    }
    // The film is over soon, as if someone pulled the plug.
    let deadline = Instant::now() + Duration::from_secs(4);
    while share.problem().is_none() {
        assert!(Instant::now() < deadline, "still going");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(share.problem().unwrap().contains("camera is gone"), "{:?}", share.problem());
}

#[test]
#[ignore = "opens a window on the desktop and captures it"]
fn a_window_can_be_previewed() {
    // Orange: blue 0, green 128, red 255.
    let window = TestWindow::open(0x0000_80ff);
    let source = Source::Window { handle: window.handle, title: "test".into(), minimized: false };
    let (sender, pictures) = async_channel::bounded(1);
    let _preview = Preview::start(source.clone(), (320, 320), 15, sender).unwrap();
    let picture = pictures.recv_blocking().unwrap().unwrap();
    assert_eq!((picture.width, picture.height), (320, 180));
    assert_pixel(&picture.pixels, 320, (160, 90), [0, 128, 255]);
    let (sender, found) = async_channel::unbounded();
    let started = Instant::now();
    glimpses(vec![source], (192, 108), sender).unwrap();
    let (_, picture) = found.recv_blocking().unwrap();
    println!("a glimpse took {:?}", started.elapsed());
    assert_pixel(&picture.pixels, picture.width, (picture.width / 2, picture.height / 2), [0, 128, 255]);
    drop(window);
    let end = std::iter::from_fn(|| pictures.recv_blocking().ok()).last().unwrap();
    assert!(end.is_err_and(|error| error.to_string().contains("closed")));
}

/// The colours in `area` of the desktop, as 0x00RRGGBB. Only for places the test has covered with its own windows.
fn colours_on_screen(area: RECT) -> Vec<u32> {
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    let mut pixels = vec![0u32; (width * height) as usize];
    let mut format = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let before = SelectObject(memory, bitmap.into());
        BitBlt(memory, 0, 0, width, height, Some(screen), area.left, area.top, SRCCOPY).unwrap();
        SelectObject(memory, before);
        let into = Some(pixels.as_mut_ptr().cast());
        assert_eq!(GetDIBits(memory, bitmap, 0, height as u32, into, &mut format, DIB_RGB_COLORS), height);
        let _ = (DeleteObject(bitmap.into()), DeleteDC(memory), ReleaseDC(None, screen));
    }
    pixels.into_iter().map(|pixel| pixel & 0x00ff_ffff).collect()
}

/// Windows can draw a yellow border around what is captured. It shows on the desktop, not in the pictures.
#[test]
#[ignore = "opens two windows on the desktop, captures one of them, and looks at the screen where they are"]
fn no_border_is_drawn_around_what_is_shared() {
    let (blue, green) = (0x0020_40a0, 0x0030_9050);
    // The colours are the other way round when making a window.
    let turned = |colour: u32| colour.swap_bytes() >> 8;
    let around = RECT { left: 40, top: 40, right: 680, bottom: 400 };
    let _backdrop = TestWindow::open_at(turned(blue), around, true);
    let window = TestWindow::open_at(turned(green), RECT { left: 140, top: 120, right: 580, bottom: 320 }, true);
    std::thread::sleep(Duration::from_millis(400));
    // Away from the edges, where the desktop may shine through or cast a shadow.
    let area = RECT { left: 100, top: 90, right: 620, bottom: 350 };
    let strange = || colours_on_screen(area).into_iter().filter(|colour| ![blue, green].contains(colour)).count();
    assert_eq!(strange(), 0, "something else is in front of the test's windows");

    let source = Source::Window { handle: window.handle, title: "test".into(), minimized: false };
    let (sender, frames) = async_channel::bounded(64);
    let share = Share::start(source, ShareSettings { fps: 60, quality: Quality::P1080 }, sender, None).unwrap();
    let mut most = 0;
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(75));
        most = most.max(strange());
    }
    assert!(share.problem().is_none() && !frames.is_empty(), "nothing was captured");
    assert_eq!(most, 0, "a border was drawn, {most} pixels of it");
}

#[test]
#[ignore = "opens windows on the desktop and captures one of them"]
fn a_stream_is_shown_in_the_app_or_in_a_window_of_its_own() {
    let settings = ShareSettings { fps: 60, quality: Quality::P1080 };
    let (sender, frames) = async_channel::bounded(64);
    let pattern = Share::start(Source::Pattern, settings, sender, None).unwrap();
    let viewer = Viewer::start("Test stream".into(), frames, || ()).unwrap();
    let keeps_up = |wait| {
        std::thread::sleep(Duration::from_millis(wait));
        let stats = viewer.stats();
        println!("{}", stats.text());
        assert!(!viewer.failed(), "{:?}", viewer.problem());
        assert_eq!((stats.width, stats.height), (1280, 720));
        assert!((55..=65).contains(&stats.fps), "{} frames a second shown", stats.fps);
    };
    keeps_up(2300);
    assert!(!viewer.has_picture(), "the app has not said how large it is yet");
    // As when the window is dragged larger.
    for step in 0..60 {
        viewer.set_size(640 + step * 7, 480 + step * 3);
        std::thread::sleep(Duration::from_millis(8));
    }
    assert!(viewer.has_picture());
    viewer.pop_out(false);
    keeps_up(2300);
    assert!(viewer.is_outside());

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

    // Closing the window brings the stream back into the app.
    unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
    std::thread::sleep(Duration::from_millis(300));
    assert!(!viewer.is_outside() && !unsafe { IsWindow(Some(window)) }.as_bool());
    keeps_up(2000);
    // Nor is the window left when it is over.
    viewer.pop_out(false);
    std::thread::sleep(Duration::from_millis(500));
    let window = HWND(viewer.window() as *mut _);
    assert!(unsafe { IsWindow(Some(window)) }.as_bool());
    drop((viewer, pattern));
    std::thread::sleep(Duration::from_millis(500));
    assert!(!unsafe { IsWindow(Some(window)) }.as_bool());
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

/// The sound arriving for `time`, left and right in turn.
fn record(chunks: &async_channel::Receiver<Vec<f32>>, time: Duration) -> Vec<f32> {
    let until = Instant::now() + time;
    let mut all = Vec::new();
    while Instant::now() < until {
        match chunks.try_recv() {
            Ok(samples) => all.extend(samples),
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    }
    all
}

/// Its loudness, and how many moments of it came.
fn listen(chunks: &async_channel::Receiver<Vec<f32>>, time: Duration) -> (f32, usize) {
    let samples = record(chunks, time);
    let sum: f32 = samples.iter().map(|sample| sample * sample).sum();
    ((sum / samples.len().max(1) as f32).sqrt(), samples.len() / 2)
}

/// How loud one pitch is in it: 1 for the loudest there can be.
fn pitch(samples: &[f32], frequency: f32) -> f32 {
    // Every 10 Hz fits a whole number of times into 100 ms, so that one pitch does not count towards another.
    let blocks = samples.as_chunks::<9600>().0;
    let loudness = |block: &[f32; 9600]| {
        let (mut across, mut up) = (0.0, 0.0);
        for (moment, [left, _]) in block.as_chunks::<2>().0.iter().enumerate() {
            let (sin, cos) = (moment as f32 * frequency / 48_000.0 * std::f32::consts::TAU).sin_cos();
            (across, up) = (across + left * cos, up + left * sin);
        }
        across.hypot(up) / 2400.0
    };
    blocks.iter().map(loudness).sum::<f32>() / blocks.len().max(1) as f32
}

#[test]
fn the_test_pattern_comes_with_a_tone() {
    let (sender, chunks) = async_channel::bounded(64);
    let sound = Sound::start(Wanted::Tone, sender).unwrap();
    let (loudness, moments) = listen(&chunks, Duration::from_millis(500));
    assert!((20_000..=26_000).contains(&moments), "{moments} moments in half a second");
    assert!((0.06..0.08).contains(&loudness), "loudness {loudness}");
    assert_eq!(sound.problem(), None);
}

/// Plays a quiet tone into a virtual speaker nobody hears, until what it returns is dropped.
fn play(frequency: f64) -> Option<cpal::Stream> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    let speakers = cpal::default_host().output_devices().unwrap().find(|device| {
        device.description().is_ok_and(|description| description.name().contains("Steam Streaming Speakers"))
    });
    let Some(speakers) = speakers else {
        println!("no virtual speaker here; not testing, so nothing is played aloud");
        return None;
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
                    let turns = (moment as f64 * frequency / f64::from(rate)).fract() as f32;
                    frame.fill((turns * std::f32::consts::TAU).sin() * 0.2);
                    moment += 1;
                }
            },
            |error| eprintln!("{error}"),
            None,
        )
        .unwrap();
    playing.play().unwrap();
    Some(playing)
}

#[test]
#[ignore = "plays a quiet tone into a virtual speaker (Steam Streaming Speakers) and captures this program only"]
fn this_programs_sound_is_captured() {
    let Some(playing) = play(440.0) else { return };
    let (sender, chunks) = async_channel::bounded(256);
    let us = Wanted::Program(std::process::id());
    let sound = Sound::start_in(u32::MAX, us, programs::heard, sender).unwrap();
    let (loudness, moments) = listen(&chunks, Duration::from_millis(1500));
    println!("{moments} moments at loudness {loudness:.3}");
    assert_eq!(sound.problem(), None);
    assert!(moments > 48_000, "only {moments} moments in 1.5 s");
    // A 0.2 tone has a loudness of 0.14; the virtual speaker's volume may change it.
    assert!(loudness > 0.01, "nothing was heard: {loudness}");
    drop(sound);

    // If the call is in this program, its sound is never shared.
    let (sender, chunks) = async_channel::bounded(256);
    let sound = Sound::start(us, sender).unwrap();
    let (loudness, _) = listen(&chunks, Duration::from_millis(1000));
    assert_eq!((loudness, sound.problem()), (0.0, None), "the call was heard");
    drop(playing);
}

/// Another program that plays a tone. It ends with this.
struct Playing(std::process::Child);

impl Playing {
    /// Starts a copy of this test program under another name, for `plays_a_tone`.
    fn start(folder: &std::path::Path, name: &str, frequency: f32) -> Self {
        let program = folder.join(name);
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let mut command = std::process::Command::new(program);
        command.args(["--ignored", "--exact", "tests::plays_a_tone"]).env(TONE, frequency.to_string());
        Self(command.stdout(std::process::Stdio::null()).spawn().unwrap())
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const TONE: &str = "EARLYBIRD_TEST_TONE";

#[test]
#[ignore = "is the program that others here start to have a tone played"]
fn plays_a_tone() {
    let Some(frequency) = std::env::var(TONE).ok().and_then(|tone| tone.parse().ok()) else { return };
    let _playing = play(frequency);
    // It is ended sooner, unless something went wrong.
    std::thread::sleep(Duration::from_secs(20));
}

/// Of the programs that may play something, only those this test has started. The rest is nobody's business.
fn ours() -> anyhow::Result<Vec<u32>> {
    let running = Programs::running()?;
    Ok(programs::heard()?.into_iter().filter(|id| running.is_child(*id, std::process::id())).collect())
}

/// What a whole screen comes with, while a game plays and people talk in another program.
#[test]
#[ignore = "plays quiet tones into a virtual speaker (Steam Streaming Speakers) and captures only those"]
fn a_call_in_another_program_is_not_heard() {
    if play(440.0).is_none() {
        return;
    }
    const GAME: f32 = 440.0;
    const CALL: f32 = 1000.0;
    const LATER: f32 = 660.0;
    let folder = tempfile::tempdir().unwrap();
    let game = Playing::start(folder.path(), "game.exe", GAME);
    let call = Playing::start(folder.path(), "teamspeak.exe", CALL);
    // Both have to play before anything is listened to: without a call there is no need to tell programs apart.
    let (game_id, call_id) = (game.0.id(), call.0.id());
    let taps = move || {
        let _com = Media::start().unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        while !matches!(ours(), Ok(heard) if heard.contains(&game_id) && heard.contains(&call_id)) {
            assert!(Instant::now() < deadline, "the tones do not play");
            std::thread::sleep(Duration::from_millis(50));
        }
        Programs::running().unwrap().taps(Wanted::Everything, std::process::id(), || ours().unwrap())
    };
    assert_eq!(std::thread::spawn(taps).join().unwrap(), [Tap::Only(game_id)]);

    let (sender, chunks) = async_channel::bounded(1024);
    let sound = Sound::start_in(std::process::id(), Wanted::Everything, ours, sender).unwrap();
    let hear = |what: &str| {
        record(&chunks, Duration::from_millis(1200)); // Until it has settled.
        let samples = record(&chunks, Duration::from_millis(1000));
        let [game, call, later] = [GAME, CALL, LATER].map(|frequency| pitch(&samples, frequency));
        println!("{what}: game {game:.4}, call {call:.4}, later game {later:.4}");
        assert_eq!(sound.problem(), None);
        assert!(call < game / 1000.0, "the call is heard");
        (game, later)
    };
    let (before, _) = hear("a game and a call");
    assert!(before > 0.05, "the game is not heard");
    let _later = Playing::start(folder.path(), "later.exe", LATER);
    let (game, later) = hear("another game that starts later");
    assert!(game > before * 0.9 && later > before * 0.9, "a game is not heard");
}

/// A screen where a lot changes: the test pattern, with static over its lowest quarter.
struct Busy {
    pattern: Pattern,
    screen: ID3D11Texture2D,
    /// The NV12 picture, ready to be encoded.
    picture: ID3D11Texture2D,
    converter: Converter,
    noise: u64,
    count: u64,
}

impl Busy {
    fn new(gpu: &Gpu, (width, height): (u32, u32)) -> Self {
        let size = (width, height);
        Self {
            pattern: Pattern::new(width, height),
            screen: gpu.texture(width, height, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap(),
            picture: gpu.texture(width, height, DXGI_FORMAT_NV12).unwrap(),
            converter: Converter::new(gpu, size, Colour::Rgb, size, Colour::Video).unwrap(),
            noise: 0x2545_f491_4f6c_dd1d,
            count: 0,
        }
    }

    fn draw(&mut self, gpu: &Gpu) {
        self.pattern.draw(self.count);
        self.count += 1;
        let (width, height) = (self.pattern.width, self.pattern.height);
        for pixel in self.pattern.pixels[(width * height * 3) as usize..].as_chunks_mut::<4>().0 {
            self.noise ^= self.noise << 13;
            self.noise ^= self.noise >> 7;
            self.noise ^= self.noise << 17;
            *pixel = (self.noise as u32 & 0x3f3f_3f3f | 0xff00_0000).to_le_bytes();
        }
        let pixels = self.pattern.pixels.as_ptr().cast();
        unsafe { gpu.context.UpdateSubresource(&self.screen, 0, None, pixels, width * 4, 0) };
        self.converter.draw(gpu, &self.screen, 0, whole(width, height), &self.picture).unwrap();
    }
}

/// Without a graphics card that can, the processor has to make the pictures in the time there is.
#[test]
fn the_processor_makes_full_hd_pictures_in_time() {
    let _media = Media::start().unwrap();
    let gpu = Gpu::new().unwrap();
    let (width, height, fps) = (1920, 1080, 60);
    let bitrate = Quality::P1080.bitrate(fps);
    let mut encoder = Encoder::software(EncoderSettings { width, height, fps, bitrate }).unwrap();
    let mut busy = Busy::new(&gpu, (width, height));
    let (mut spent, mut bytes) = (Duration::ZERO, 0);
    const COUNT: u32 = 60;
    for index in 0..COUNT {
        busy.draw(&gpu);
        let started = Instant::now();
        let frames = encoder.encode(&gpu, &busy.picture, u64::from(index) * 1_000_000 / 60, false).unwrap();
        spent += started.elapsed();
        bytes += frames.iter().map(|frame| frame.data.len()).sum::<usize>();
    }
    let each = spent.as_secs_f64() * 1000.0 / f64::from(COUNT);
    println!("{each:.1} ms a picture, {:.1} Mbit/s", bytes as f64 * 8.0 / 1e6);
    // Slow computers send less instead, so this only catches the encoder being left at its slowest.
    assert!(each < 35.0, "{each} ms a picture");
}

/// The bits a second, for each of three stretches with a different wish.
fn rates(gpu: &Gpu, mut encoder: Encoder, wishes: [u32; 3], fps: u32) -> [f64; 3] {
    let mut busy = Busy::new(gpu, (1280, 720));
    let mut index = 0;
    wishes.map(|wish| {
        encoder.set_bitrate(wish);
        let mut bytes = 0;
        // The first second is for getting there.
        for n in 0..fps * 4 {
            busy.draw(gpu);
            let mut frames = encoder.encode(gpu, &busy.picture, index * 1_000_000 / u64::from(fps), false).unwrap();
            frames.extend(encoder.collect().unwrap());
            index += 1;
            if n >= fps {
                bytes += frames.iter().map(|frame| frame.data.len()).sum::<usize>();
            }
        }
        bytes as f64 * 8.0 / 3.0
    })
}

#[test]
fn encoders_change_their_bitrate_at_once() {
    let _media = Media::start().unwrap();
    let gpu = Gpu::new().unwrap();
    let settings = EncoderSettings { width: 1280, height: 720, fps: 60, bitrate: 6_000_000 };
    let wishes = [6_000_000, 2_000_000, 6_000_000];
    for encoder in [Encoder::new(&gpu, settings).unwrap(), Encoder::software(settings).unwrap()] {
        let name = encoder.name.clone();
        let got = rates(&gpu, encoder, wishes, settings.fps);
        println!("{name}: asked for {wishes:?}, got {:?}", got.map(|rate| rate as u32));
        assert!(got[1] < got[0] * 0.6 && got[1] < got[2] * 0.6, "{name}: {got:?}");
        assert!(got[1] < 3_500_000.0, "{name}: {got:?}");
    }
}

#[test]
fn a_share_slows_down_for_a_slow_connection_and_says_so() {
    for with in [With::Best, With::Processor] {
        let (sender, frames) = async_channel::unbounded();
        let settings = ShareSettings { fps: 60, quality: Quality::P720 };
        let share = Share::start_with(with, Source::Pattern, settings, sender, None).unwrap();
        receive(&frames, Duration::from_millis(2200));
        let before = share.stats();
        assert!(before.fps >= 50 && before.eased.is_none(), "{before:?}");
        assert!(with == With::Best || !before.hardware, "{before:?}");
        share.control().set_bitrate(1_250_000);
        receive(&frames, Duration::from_millis(2300));
        let slow = share.stats();
        assert!((25..=35).contains(&slow.fps) && slow.eased == Some(Eased::Connection), "{slow:?}");
        assert!(slow.bitrate < 2_000_000, "{slow:?}");
        share.control().set_bitrate(u32::MAX);
        receive(&frames, Duration::from_millis(2300));
        let after = share.stats();
        assert!(after.fps >= 50 && after.eased.is_none(), "{after:?}");
        assert_eq!(share.problem(), None);
    }
}
