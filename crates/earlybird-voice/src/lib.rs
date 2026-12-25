//! Voice chat: microphone to Opus packets, and packets back to sound.
//! Nothing here knows about the network; packets go in and come out.

mod board;
mod chime;
mod codec;
mod devices;
mod engine;
mod jitter;
pub mod keys;
mod noise;
mod pack;
mod priority;
mod screen_sound;
mod session;
mod soundcheck;
mod synth;

pub use board::{MAX_BOARD_SECONDS, pack_sound, unpack_sound};
pub use chime::{Chime, play_alone};
pub use devices::{DeviceInfo, input_devices, microphone, output_devices};
pub use engine::{Engine, MAX_VOLUME, SILENCE, Spoken, Volumes};
pub use noise::Noise;
pub use pack::{MAX_CHIME_SECONDS, MAX_SOUND_PACK_BYTES, SoundPack};
pub use session::{Audio, Cuts, Meter, Said, ScreenLinks, Session, Status};
pub use soundcheck::SoundCheck;

/// Voices are processed as 48 kHz mono; screens' sound and playback are stereo.
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples in one 20 ms packet.
pub const FRAME: usize = 960;
/// 10 ms, the piece that sound is cleaned in.
pub(crate) const BLOCK: usize = 480;
/// Largest packet accepted from anyone.
pub const MAX_PACKET: usize = 1275;

/// A member's public key.
pub type PeerId = [u8; 32];
