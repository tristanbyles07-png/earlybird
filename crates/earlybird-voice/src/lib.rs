//! Voice chat: microphone to Opus packets, and packets back to sound.
//! Nothing here knows about the network; packets go in and come out.

mod codec;
mod devices;
mod engine;
mod jitter;
mod screen_sound;
mod session;
mod synth;

pub use devices::{DeviceInfo, input_devices, output_devices};
pub use engine::Engine;
pub use session::{Audio, ScreenLinks, Session, Status};

/// Voices are processed as 48 kHz mono; screens' sound and playback are stereo.
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples in one 20 ms packet.
pub const FRAME: usize = 960;
/// Largest packet accepted from anyone.
pub const MAX_PACKET: usize = 1275;

/// A member's public key.
pub type PeerId = [u8; 32];
