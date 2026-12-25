//! Attacks the sound decoder, a translation of C that checks its own reach nowhere: damaged packets, with each piece of
//! memory it uses set right against a part that nobody may touch. One step too far and Windows ends the test.

use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use unsafe_libopus::{
    OPUS_APPLICATION_AUDIO, OPUS_APPLICATION_VOIP, OPUS_SET_BITRATE_REQUEST, OPUS_SET_INBAND_FEC_REQUEST,
    OPUS_SET_PACKET_LOSS_PERC_REQUEST, opus_decode_float, opus_decoder_create, opus_decoder_destroy, opus_encode_float,
    opus_encoder_create, opus_encoder_ctl, opus_encoder_destroy,
};
use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

const PAGE: usize = 4096;
/// 20 ms.
const FRAME: usize = 960;

thread_local! {
    /// Whether what this thread asks for is fenced off, which is slow.
    static FENCED: Cell<bool> = const { Cell::new(false) };
}

/// Puts each piece at the very end of pages of its own. The page after them is set aside, but not there.
struct Fences;

fn pages(layout: Layout) -> usize {
    layout.size().div_ceil(PAGE) * PAGE
}

/// Only fenced pieces start this far into a page, or have this size: the others go by the system's own allocator, and the
/// mark in front of them says which they are.
const MARK: usize = 64;

// SAFETY: hands out memory of the size and alignment asked for, and gives it back the way it came.
unsafe impl GlobalAlloc for Fences {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe {
            let fenced = FENCED.get() && layout.align() <= MARK;
            if !fenced {
                let (all, before) = marked(layout);
                let start = std::alloc::System.alloc(all);
                if start.is_null() {
                    return start;
                }
                let piece = start.add(before);
                piece.sub(1).write(0);
                return piece;
            }
            // The mark has a page before the piece.
            let there = pages(layout) + PAGE;
            let start = VirtualAlloc(None, there + PAGE, MEM_RESERVE, PAGE_READWRITE).cast::<u8>();
            if start.is_null() || VirtualAlloc(Some(start.cast()), there, MEM_COMMIT, PAGE_READWRITE).is_null() {
                return null_mut();
            }
            let piece = start.add((there - layout.size()) & !(layout.align() - 1));
            // What is not written yet should not look like a nought.
            piece.write_bytes(0xA5, layout.size());
            piece.sub(1).write(1);
            piece
        }
    }

    unsafe fn dealloc(&self, piece: *mut u8, layout: Layout) {
        unsafe {
            if piece.sub(1).read() == 0 {
                let (all, before) = marked(layout);
                return std::alloc::System.dealloc(piece.sub(before), all);
            }
            assert_eq!(piece.sub(1).read(), 1, "something wrote in front of its memory");
            let there = pages(layout) + PAGE;
            let start = piece.sub((there - layout.size()) & !(layout.align() - 1));
            let _ = VirtualFree(start.cast(), 0, MEM_RELEASE);
        }
    }
}

fn marked(layout: Layout) -> (Layout, usize) {
    let before = layout.align().max(16);
    (Layout::from_size_align(layout.size() + before, before).unwrap(), before)
}

#[global_allocator]
static MEMORY: Fences = Fences;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

/// Real packets of all kinds: for voices and for music, from rough to fine, with and without spare copies.
fn packets() -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    let mut dice = Dice(7);
    for channels in [1, 2] {
        for application in [OPUS_APPLICATION_VOIP, OPUS_APPLICATION_AUDIO] {
            for bitrate in [6_000, 12_000, 20_000, 32_000, 64_000, 256_000] {
                // SAFETY: as in `codec.rs`: valid settings, and buffers as long as we say.
                unsafe {
                    let mut error = 0;
                    let encoder = opus_encoder_create(48_000, channels, application, &mut error);
                    assert!(!encoder.is_null() && error == 0);
                    opus_encoder_ctl!(encoder, OPUS_SET_BITRATE_REQUEST, bitrate);
                    opus_encoder_ctl!(encoder, OPUS_SET_INBAND_FEC_REQUEST, 1);
                    opus_encoder_ctl!(encoder, OPUS_SET_PACKET_LOSS_PERC_REQUEST, 20);
                    for part in 0..12 {
                        let sound: Vec<f32> = (0..FRAME * channels as usize)
                            .map(|n| {
                                let at = (part * FRAME + n / channels as usize) as f32;
                                (at * 0.02).sin() * 0.4 + (at * 0.31).sin() * 0.1 + dice.roll(1000) as f32 / 9000.
                            })
                            .collect();
                        let mut packet = vec![0; 1275];
                        let length =
                            opus_encode_float(encoder, sound.as_ptr(), FRAME as i32, packet.as_mut_ptr(), 1275);
                        assert!(length > 0);
                        packet.truncate(length as usize);
                        all.push(packet);
                    }
                    opus_encoder_destroy(encoder);
                }
            }
        }
    }
    all
}

fn damaged(good: &[Vec<u8>], dice: &mut Dice) -> Vec<u8> {
    if dice.roll(8) == 0 {
        return (0..1 + dice.roll(1275)).map(|_| dice.roll(256) as u8).collect();
    }
    let mut packet = good[dice.roll(good.len())].clone();
    for _ in 0..dice.roll(6) {
        let at = dice.roll(packet.len());
        match dice.roll(6) {
            0 => packet[at] = dice.roll(256) as u8,
            1 => packet[at] ^= 1 << dice.roll(8),
            // The first byte says how the rest is to be read.
            2 => packet[0] = dice.roll(256) as u8,
            3 => packet[0] = packet[0] & 0xFC | dice.roll(4) as u8,
            4 => packet.truncate(at.max(1)),
            _ => packet.extend((0..dice.roll(1276 - packet.len().min(1275))).map(|_| dice.roll(256) as u8)),
        }
    }
    packet.truncate(1275);
    packet
}

fn attack(good: &[Vec<u8>], seed: u64, time: Duration) -> (u32, u32) {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (mut tried, mut taken) = (0, 0);
    let start = Instant::now();
    FENCED.set(true);
    while start.elapsed() < time {
        let channels = 1 + dice.roll(2);
        // SAFETY: that it stays within what it is given is what this is to find out.
        unsafe {
            let mut error = 0;
            let decoder = opus_decoder_create(48_000, channels as i32, &mut error);
            assert!(!decoder.is_null() && error == 0);
            // What came before changes how a packet is read.
            for _ in 0..200 {
                let mut sound = vec![0f32; FRAME * channels];
                let packet = damaged(good, &mut dice).into_boxed_slice();
                let (data, length) = match dice.roll(12) {
                    0 => (null(), 0),
                    _ => (packet.as_ptr(), packet.len() as i32),
                };
                let spare = i32::from(dice.roll(5) == 0);
                let got = opus_decode_float(decoder, data, length, sound.as_mut_ptr(), FRAME as i32, spare);
                assert!(got <= FRAME as i32);
                tried += 1;
                taken += u32::from(got > 0);
            }
            opus_decoder_destroy(decoder);
        }
    }
    FENCED.set(false);
    (tried, taken)
}

/// Set `EARLYBIRD_ATTACK_SECONDS` to go on for longer.
#[test]
fn damaged_sound_never_reaches_beyond_its_memory() {
    let time = std::env::var("EARLYBIRD_ATTACK_SECONDS").ok().and_then(|text| text.parse().ok()).unwrap_or(5);
    let good = packets();
    let done: Vec<_> = std::thread::scope(|scope| {
        let good = &good;
        let threads: Vec<_> =
            (1..=4).map(|seed| scope.spawn(move || attack(good, seed, Duration::from_secs(time)))).collect();
        threads.into_iter().map(|thread| thread.join().unwrap()).collect()
    });
    let (tried, taken) = done.iter().fold((0, 0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
    println!("{tried} damaged packets, {taken} of them played");
    assert!(tried > 1000 && taken > 0 && taken < tried);
}

/// That the fences are there: without them, the test above would say nothing.
#[test]
fn a_fence_stands_behind_each_piece() {
    use windows::Win32::System::Memory::{MEM_RESERVE, MEMORY_BASIC_INFORMATION, VirtualQuery};
    FENCED.set(true);
    let piece = vec![1u8; 100].into_boxed_slice();
    FENCED.set(false);
    let end = piece.as_ptr_range().end;
    let mut about = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: only asks Windows about that place.
    unsafe { VirtualQuery(Some(end.cast()), &mut about, size_of_val(&about)) };
    assert_eq!((end as usize % PAGE, about.State), (0, MEM_RESERVE));
}
