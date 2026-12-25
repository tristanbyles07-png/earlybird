//! The mailbox: where things wait, locked, for people who are away. It knows who left what for whom, how large it is and
//! when, and nothing of what is in it.
//!
//! The rules are here once. They run on this PC for tests (`local`), and in a Worker at Cloudflare (`worker/`).
#![forbid(unsafe_code)]

mod ask;
#[cfg(feature = "local")]
pub mod local;
mod rules;

pub use ask::{Answer, Ask, Left, Signed, Waiting};
pub use rules::{Fingerprint, Limits, Rules, SCHEMA, Shelf, Table, Value};

/// Someone's public key, as everywhere in Earlybird.
pub type Key = [u8; 32];
/// Chosen at random by whoever leaves a parcel.
pub type ParcelId = [u8; 16];

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// How long a parcel waits.
pub const KEEP_MS: u64 = 30 * DAY_MS;
/// How long a file may take to arrive entirely.
const UNFINISHED_MS: u64 = 2 * DAY_MS;
/// How far a clock may be off.
pub const FRESH_MS: u64 = 5 * 60 * 1000;
/// Files travel in locked pieces of this size, before locking.
pub const PIECE: usize = 8 * 1024 * 1024;
/// What locking may add to a piece.
pub const LOCK: usize = 64;
/// The most in a parcel besides pieces.
pub const MAX_CONTENTS: usize = 256 * 1024;
/// The most in the pieces of one: 100 MB of files, with the list of them.
pub const MAX_FILE: u64 = 110 * 1024 * 1024;
/// Most people one parcel is for.
pub const MAX_PEOPLE: usize = 200;
/// Most parcels named in one question.
pub const MAX_IDS: usize = 50;
