//! Screen sharing: capturing a screen or window, encoding it with Windows' H.264 encoder (on the graphics card when it
//! can), and showing someone else's stream in its own window.

mod activity;
mod camera;
mod capture;
mod corners;
mod d3d;
mod decoder;
mod encoder;
mod mf;
mod mixer;
mod pace;
mod pattern;
mod playout;
mod preview;
mod programs;
mod share;
mod sound;
mod sound_file;
mod sources;
mod viewer;
mod words;

#[cfg(test)]
mod tests;

pub use activity::{game, music};
pub use camera::cameras;
pub use corners::Corners;
pub use earlybird_core::VideoFrame;
pub use pace::Eased;
pub use preview::{Picture, Preview, glimpses};
pub use programs::is_for_calls;
pub use share::{Control, Quality, Share, ShareSettings, ShareStats, sharpness};
pub use sound_file::read_sound;
pub use sources::{Source, sources};
pub use viewer::{Surface, Viewer, ViewerStats};
pub use words::{Drawn, Words, draw_words};

/// A bitrate for people: "6.1 Mbit/s", or "40 kbit/s" when small, as for a still picture.
pub fn rate_text(bits_per_second: u64) -> String {
    if bits_per_second < 1_000_000 {
        format!("{} kbit/s", bits_per_second / 1000)
    } else {
        format!("{:.1} Mbit/s", bits_per_second as f64 / 1e6)
    }
}
