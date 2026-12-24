//! How sharp a stream is for its bits: made-up scenes are encoded, decoded and compared with what went in.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::Instant;

use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12};

use super::whole;
use crate::VideoFrame;
use crate::d3d::{Colour, Converter, Gpu};
use crate::decoder::Decoder;
use crate::encoder::{Encoder, EncoderSettings};
use crate::mf::Media;

const FPS: u32 = 60;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scene {
    /// A detailed world that slides past, with things moving in it, as in a game.
    Game,
    /// Lines of small letters that stand still and are scrolled now and then.
    Text,
}

/// A picture larger than the screen, of which each frame shows a part.
struct World {
    shown: (u32, u32),
    width: usize,
    pixels: Vec<u32>,
    scene: Scene,
}

fn noise(x: i64, y: i64) -> f32 {
    let mut n = (x.wrapping_mul(0x1f1f_1f1f) ^ y.wrapping_mul(0x5f35_6495)) as u64;
    n = (n ^ (n >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    n = (n ^ (n >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((n ^ (n >> 31)) & 0xffff) as f32 / 65535.0
}

/// Noise without edges, at one scale.
fn smooth(x: f32, y: f32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy, tx, ty) = (fx as i64, fy as i64, x - fx, y - fy);
    let (tx, ty) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let top = noise(ix, iy) * (1.0 - tx) + noise(ix + 1, iy) * tx;
    let bottom = noise(ix, iy + 1) * (1.0 - tx) + noise(ix + 1, iy + 1) * tx;
    top * (1.0 - ty) + bottom * ty
}

impl World {
    fn new(scene: Scene, shown: (u32, u32)) -> Self {
        let (width, height) = (shown.0 as usize * 2, shown.1 as usize * 2);
        let mut pixels = vec![0u32; width * height];
        for (at, pixel) in pixels.iter_mut().enumerate() {
            let (x, y) = (at % width, at / width);
            *pixel = match scene {
                Scene::Game => {
                    let (x, y) = (x as f32, y as f32);
                    let land = smooth(x / 220.0, y / 220.0);
                    let detail = smooth(x / 24.0, y / 24.0) * 0.35 + smooth(x / 6.0, y / 6.0) * 0.2;
                    let light = land * 0.5 + detail + smooth(x / 2.0, y / 2.0) * 0.08;
                    let part = |scale: f32| ((light * scale).clamp(0.0, 1.0) * 255.0) as u32;
                    if land > 0.55 {
                        part(0.55) | part(0.95) << 8 | part(0.6) << 16
                    } else {
                        part(1.1) | part(0.7) << 8 | part(0.45) << 16
                    }
                }
                Scene::Text => {
                    // Letters of 8 by 16, five dots by nine, with spaces between words and after lines.
                    let (letter, line) = (x / 8, y / 18);
                    let (dx, dy) = (x % 8, y % 18);
                    let there = noise(letter as i64, line as i64) > 0.18 && letter % 240 < 60 + (line * 37) % 150;
                    let dot = noise((letter * 8 + dx / 2) as i64 + 7, (line * 18 + dy / 2) as i64 + 3) > 0.5;
                    if there && dx < 6 && (3..14).contains(&dy) && dot { 0x00d4_d4d4 } else { 0x001e_1e1e }
                }
            };
        }
        Self { shown, width, pixels, scene }
    }

    /// What is on screen at a frame.
    fn draw(&self, frame: usize, out: &mut [u32]) {
        let (width, height) = (self.shown.0 as usize, self.shown.1 as usize);
        let (left, top) = match self.scene {
            // Around in a wide circle: about ten dots a frame.
            Scene::Game => {
                let angle = frame as f32 / 90.0;
                let along = |size: usize, turn: f32| (size as f32 * (0.48 + 0.46 * turn)) as usize;
                (along(width, angle.sin()), along(height, (angle * 0.8).cos()))
            }
            Scene::Text => (0, frame / 60 * 54 + (frame % 60).min(9) * 6),
        };
        for (row, line) in out.chunks_exact_mut(width).enumerate() {
            let from = (row + top) * self.width + left;
            line.copy_from_slice(&self.pixels[from..from + width]);
        }
        if self.scene == Scene::Game {
            for thing in 0..12usize {
                let (x, y) =
                    ((thing * 331 + frame * (5 + thing % 7)) % (width - 120), 60 + (thing * 173) % (height - 200));
                for row in y..y + 100 {
                    let colour = 0x0020_3040 * (1 + thing as u32 % 5) + (row as u32 % 16) * 0x0004_0404;
                    out[row * width + x..row * width + x + 90].fill(colour);
                }
            }
        }
    }
}

/// The brightness of every point, a row after the other.
fn brightness(gpu: &Gpu, picture: &ID3D11Texture2D, (width, height): (u32, u32)) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let rows = |data: *const u8, pitch: usize| {
        (0..height)
            .flat_map(|row| unsafe { std::slice::from_raw_parts(data.add(row * pitch), width) })
            .copied()
            .collect()
    };
    gpu.read(picture, rows).unwrap()
}

/// Peak signal to noise, in decibels: half a point more is about to be seen, 40 looks the same.
fn likeness(one: &[u8], other: &[u8]) -> f64 {
    let error: u64 = one.iter().zip(other).map(|(a, b)| u64::from(a.abs_diff(*b)).pow(2)).sum();
    10.0 * (255.0 * 255.0 * one.len() as f64 / error.max(1) as f64).log10()
}

/// Encodes a scene and passes on what comes out: which picture went in last, when that was, and the frame.
fn play(
    gpu: &Gpu,
    encoder: &mut Encoder,
    world: &World,
    frames: usize,
    mut before: impl FnMut(usize, &mut Encoder, &ID3D11Texture2D) -> bool,
    mut after: impl FnMut(usize, VideoFrame),
) {
    let (width, height) = world.shown;
    let screen = gpu.texture(width, height, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    let pictures: Vec<_> = (0..4).map(|_| gpu.texture(width, height, DXGI_FORMAT_NV12).unwrap()).collect();
    let converter = Converter::new(gpu, world.shown, Colour::Rgb, world.shown, Colour::Video).unwrap();
    let mut pixels = vec![0u32; (width * height) as usize];
    for index in 0..frames {
        world.draw(index, &mut pixels);
        unsafe { gpu.context.UpdateSubresource(&screen, 0, None, pixels.as_ptr().cast(), width * 4, 0) };
        let picture = &pictures[index % pictures.len()];
        converter.draw(gpu, &screen, 0, whole(width, height), picture).unwrap();
        let key = before(index, encoder, picture);
        let mut out = encoder.encode(gpu, picture, time_of(index), key).unwrap();
        out.extend(encoder.collect().unwrap());
        out.into_iter().for_each(|frame| after(index, frame));
    }
}

fn time_of(index: usize) -> u64 {
    index as u64 * 1_000_000 / u64::from(FPS)
}

fn megabits(bytes: usize, frames: usize) -> f64 {
    bytes as f64 * 8.0 * f64::from(FPS) / frames as f64 / 1e6
}

/// When the connection gets worse, what is sent has to fit through it at once, or it piles up and everyone sees it late.
#[test]
fn less_is_sent_as_soon_as_less_is_asked_for() {
    let _media = Media::start().unwrap();
    let gpu = Gpu::new().unwrap();
    let world = World::new(Scene::Game, (1920, 1080));
    let settings = EncoderSettings { width: 1920, height: 1080, fps: FPS, bitrate: 8_000_000 };
    for mut encoder in [Encoder::new(&gpu, settings).unwrap(), Encoder::software(settings).unwrap()] {
        let mut sent = [0; 2];
        let lower = |index, encoder: &mut Encoder, _: &_| {
            if index == 90 {
                encoder.set_bitrate(3_000_000);
            }
            false
        };
        play(&gpu, &mut encoder, &world, 210, lower, |index, frame| {
            // A quarter of a second to settle.
            match index {
                30..90 => sent[0] += frame.data.len(),
                105.. => sent[1] += frame.data.len(),
                _ => {}
            }
        });
        let (first, then) = (megabits(sent[0], 60), megabits(sent[1], 105));
        println!("{}: {first:.2}, then {then:.2} Mbit/s", encoder.name);
        assert!((4.0..10.0).contains(&first), "{}: {first:.2} Mbit/s of 8", encoder.name);
        assert!((1.5..4.0).contains(&then), "{}: {then:.2} Mbit/s of 3", encoder.name);
    }
}

/// Someone joins after three seconds, and after five the connection carries less than half.
#[test]
#[ignore = "prints numbers to compare settings of the encoder by"]
fn how_sharp_for_its_bits() {
    const FRAMES: usize = 480;
    const JOINS: usize = 180;
    const SLOWS: usize = 300;
    let _media = Media::start().unwrap();
    let gpu = Gpu::new().unwrap();
    let settings = EncoderSettings { width: 1920, height: 1080, fps: FPS, bitrate: 8_000_000 };
    for scene in [Scene::Game, Scene::Text] {
        let world = World::new(scene, (1920, 1080));
        for mut encoder in [Encoder::new(&gpu, settings).unwrap(), Encoder::software(settings).unwrap()] {
            let mut decoder = Decoder::new(&gpu).unwrap();
            let originals = RefCell::new(BTreeMap::new());
            let (mut bytes, mut likenesses, mut times) = ([0; 2], [const { Vec::new() }; 2], Vec::new());
            let started = Cell::new(Instant::now());
            let before = |index: usize, encoder: &mut Encoder, picture: &_| {
                if index.is_multiple_of(5) {
                    originals.borrow_mut().insert(time_of(index), brightness(&gpu, picture, world.shown));
                }
                if index == SLOWS {
                    encoder.set_bitrate(3_000_000);
                }
                started.set(Instant::now());
                index == JOINS
            };
            play(&gpu, &mut encoder, &world, FRAMES, before, |index, frame| {
                times.push(started.get().elapsed().as_secs_f64() * 1000.0);
                let part = usize::from(index >= SLOWS);
                bytes[part] += frame.data.len();
                if decoder.decode(&gpu, &frame.data, frame.time_us).unwrap()
                    && let Some(sent) = originals.borrow_mut().remove(&frame.time_us)
                {
                    let shown = brightness(&gpu, decoder.picture().unwrap().texture, world.shown);
                    likenesses[part].push(likeness(&sent, &shown));
                }
            });
            times.sort_by(f64::total_cmp);
            println!("{scene:?}, {}: {:.1} ms a picture", encoder.name, times[times.len() / 2]);
            for (part, frames) in [SLOWS, FRAMES - SLOWS].into_iter().enumerate() {
                let found = &mut likenesses[part];
                let average = found.iter().sum::<f64>() / found.len() as f64;
                found.sort_by(f64::total_cmp);
                let (low, rate) = (found[found.len() / 20], megabits(bytes[part], frames));
                println!("  {} Mbit/s asked: {rate:.2} sent, {average:.2} dB, low {low:.2}", [8, 3][part]);
            }
        }
    }
}
