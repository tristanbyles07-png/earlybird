//! The bar for a stream: 1920×1080 at 60 pictures a second to five people for ten minutes, under 300 ms late.
//!
//! All six copies run on this computer, so this shows that encoding once and sending five copies keeps up, and what
//! that adds in delay. It says nothing about an internet connection.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use earlybird_core::ChannelKind;
use earlybird_net::{Ask, Client, Reach};
use tempfile::TempDir;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12};

use super::whole;
use crate::VideoFrame;
use crate::d3d::{Colour, Converter, Gpu};
use crate::decoder::Decoder;
use crate::encoder::{Encoder, EncoderSettings};
use crate::mf::Media;
use crate::pattern::Pattern;

const SIZE: (u32, u32) = (1920, 1080);
const FPS: u32 = 60;
/// Somewhat more than the app uses at this size, in bits a second.
const BITRATE: u32 = 10_000_000;
const WATCHERS: usize = 5;

fn person(name: &str) -> (TempDir, Client) {
    let dir = TempDir::new().unwrap();
    let client = Client::start(dir.path(), Reach::ThisComputer).unwrap();
    client.set_display_name(name).unwrap();
    (dir, client)
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What one watcher received.
#[derive(Default)]
struct Received {
    /// Milliseconds from a picture going into the encoder to its arrival (and, if it decodes, its decoding).
    delays: Vec<f64>,
    /// Pictures that arrived in each second since the start.
    seconds: Vec<u32>,
    decoded: u64,
}

fn drain(frames: async_channel::Receiver<Arc<VideoFrame>>, epoch: Instant, decode: bool) -> Received {
    // Dropped in this order: the decoder before what it runs on.
    let mut video = decode.then(|| {
        let media = Media::start().unwrap();
        let gpu = Gpu::new().unwrap();
        (Decoder::new(&gpu).unwrap(), gpu, media)
    });
    let mut received = Received::default();
    while let Ok(frame) = frames.recv_blocking() {
        if let Some((decoder, gpu, _)) = &mut video {
            received.decoded += u64::from(decoder.decode(gpu, &frame.data, frame.time_us).unwrap());
        }
        let now = epoch.elapsed();
        received.delays.push((now.as_micros() as u64).saturating_sub(frame.time_us) as f64 / 1000.0);
        let second = now.as_secs() as usize;
        received.seconds.resize(received.seconds.len().max(second + 1), 0);
        received.seconds[second] += 1;
    }
    received
}

#[test]
#[ignore = "takes ten minutes; EARLYBIRD_LOAD_SECONDS makes it shorter"]
fn five_watchers_get_full_hd_at_sixty_a_second() {
    let seconds: u64 = std::env::var("EARLYBIRD_LOAD_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(600);

    let (_dir, ada) = person("Ada");
    let server = ada.create_server("Friends").unwrap();
    let lounge = ada.node().server(&server).unwrap().channels_of(ChannelKind::Voice).next().unwrap().id;
    ada.join_voice(server, lounge, false, false).unwrap();
    let friends: Vec<_> = (0..WATCHERS)
        .map(|n| {
            let (dir, friend) = person(&format!("Friend {n}"));
            friend.join(&ada.invite_code(server).unwrap()).unwrap();
            wait("the join", || friend.node().my_servers().contains(&server));
            let key = friend.node().me();
            wait("Ada to see it", || ada.node().server(&server).unwrap().members.contains_key(&key));
            friend.join_voice(server, lounge, false, false).unwrap();
            (dir, friend)
        })
        .collect();
    wait("everyone in the channel", || ada.voice_members(server, lounge).len() == WATCHERS);

    let _media = Media::start().unwrap();
    let gpu = Gpu::new().unwrap();
    let (width, height) = SIZE;
    let mut pattern = Pattern::new(width, height);
    let screen = gpu.texture(width, height, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    let pictures: Vec<_> = (0..4).map(|_| gpu.texture(width, height, DXGI_FORMAT_NV12).unwrap()).collect();
    let converter = Converter::new(&gpu, SIZE, Colour::Rgb, SIZE, Colour::Video).unwrap();
    let settings = EncoderSettings { width, height, fps: FPS, bitrate: BITRATE };
    let mut encoder = Encoder::new(&gpu, settings).unwrap();

    let epoch = Instant::now();
    let (send, queued) = async_channel::bounded(8);
    let key_wanted = Arc::new(AtomicBool::new(true));
    let asked = key_wanted.clone();
    let (lowest, asked_rate) = (Arc::new(AtomicU32::new(BITRATE)), Arc::new(AtomicU32::new(BITRATE)));
    let (lower, rate) = (lowest.clone(), asked_rate.clone());
    ada.start_sharing(queued, BITRATE, move |ask| match ask {
        Ask::KeyFrame => asked.store(true, Ordering::Relaxed),
        Ask::Bitrate(bits) => {
            rate.store(bits, Ordering::Relaxed);
            lower.fetch_min(bits, Ordering::Relaxed);
        }
    })
    .unwrap();
    let ada_key = ada.node().me();
    let watchers: Vec<_> = friends
        .iter()
        .enumerate()
        .map(|(n, (_, friend))| {
            wait("the share", || friend.sharers(server, lounge) == [ada_key]);
            let frames = friend.watch(ada_key).unwrap();
            std::thread::spawn(move || drain(frames, epoch, n == 0))
        })
        .collect();
    wait("five watching", || ada.watchers().0 == WATCHERS);

    let interval = Duration::from_secs(1) / FPS;
    let start = Instant::now();
    let mut due = start;
    let (mut sent, mut bytes, mut dropped, mut keys, mut loss) = (0u64, 0u64, 0u64, 0u64, 0f32);
    let mut noise = 0x2545_f491_4f6c_dd1d_u64;
    let mut index = 0u64;
    while start.elapsed() < Duration::from_secs(seconds) {
        pattern.draw(index);
        // A patch of static, so the encoder has as much to do as with a busy game and fills the bitrate.
        for row in height * 3 / 4..height {
            let from = (row * width * 4) as usize;
            for pixel in pattern.pixels[from..from + width as usize * 2].as_chunks_mut::<4>().0 {
                noise ^= noise << 13;
                noise ^= noise >> 7;
                noise ^= noise << 17;
                *pixel = (noise as u32 | 0xff00_0000).to_le_bytes();
            }
        }
        unsafe { gpu.context.UpdateSubresource(&screen, 0, None, pattern.pixels.as_ptr().cast(), width * 4, 0) };
        let picture = &pictures[index as usize % pictures.len()];
        converter.draw(&gpu, &screen, 0, whole(width, height), picture).unwrap();
        let force_key = key_wanted.swap(false, Ordering::Relaxed);
        encoder.set_bitrate(asked_rate.load(Ordering::Relaxed));
        let mut out = encoder.encode(&gpu, picture, epoch.elapsed().as_micros() as u64, force_key).unwrap();
        index += 1;
        // As the app does: falling behind lowers the rate, it is not made up in a burst.
        due = (due + interval).max(Instant::now());
        loop {
            out.extend(encoder.collect().unwrap());
            for frame in out.drain(..) {
                bytes += frame.data.len() as u64;
                keys += u64::from(frame.key);
                sent += 1;
                // As the app does: a picture the network has no room for is dropped, and a fresh start asked for.
                if send.try_send(Arc::new(frame)).is_err() {
                    dropped += 1;
                    key_wanted.store(true, Ordering::Relaxed);
                }
            }
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(3)));
        }
        if index.is_multiple_of(u64::from(FPS)) {
            loss = loss.max(ada.watchers().1);
        }
    }
    let ran = start.elapsed().as_secs_f64();
    std::thread::sleep(Duration::from_secs(1));
    ada.stop_sharing();

    println!("encoder: {} (graphics card: {})", encoder.name, encoder.hardware);
    println!("lowest rate asked for: {} kbit/s", lowest.load(Ordering::Relaxed) / 1000);
    println!(
        "sharer: {sent} pictures in {ran:.0} s = {:.2} a second, {:.2} Mbit/s, {keys} key frames, \
         {dropped} dropped before the network, worst loss {:.2}%",
        sent as f64 / ran,
        bytes as f64 * 8.0 / ran / 1e6,
        loss * 100.0,
    );
    let mut failures = Vec::new();
    for (n, watcher) in watchers.into_iter().enumerate() {
        let mut received = watcher.join().unwrap();
        received.delays.sort_by(f64::total_cmp);
        let count = received.delays.len();
        assert!(count > 0, "watcher {n} got nothing");
        let at = |part: f64| received.delays[((count - 1) as f64 * part) as usize];
        // Whole seconds only: the first and last are partial.
        let mut whole_seconds: Vec<u32> = received.seconds.iter().copied().skip_while(|&c| c == 0).skip(1).collect();
        whole_seconds.truncate(seconds.saturating_sub(2) as usize);
        let worst = whole_seconds.iter().min().copied().unwrap_or(0);
        let slow = whole_seconds.iter().filter(|&&c| c < 55).count();
        let rate = count as f64 / ran;
        let decoding = if n == 0 { format!(", decoded {}", received.decoded) } else { String::new() };
        println!(
            "watcher {n}: {count} pictures = {rate:.2} a second, worst second {worst}, {slow} of {} seconds under 55, \
             delay median {:.1} ms, \
             99th percentile {:.1} ms, worst {:.1} ms{decoding}",
            whole_seconds.len(),
            at(0.5),
            at(0.99),
            at(1.0),
        );
        if rate < 55.0 || at(0.99) >= 300.0 || (n == 0 && (received.decoded as f64) < 55.0 * ran) {
            failures.push(n);
        }
    }
    assert!(failures.is_empty(), "watchers {failures:?} fell short");
}
