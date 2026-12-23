//! Earlybird's core: identities, signed events, the rules that turn events
//! into a server, and each member's local copy. No networking and no UI here.

mod event;
mod invite;
mod media;
mod node;
mod state;
mod store;

pub use event::{Action, Body, MAX_BODY_BYTES, SignedEvent};
pub use invite::Invite;
pub use media::VideoFrame;
pub use node::{Ingested, Node, VersionVector};
pub use state::{Channel, ChannelKind, Member, Message, Role, ServerState};

pub use iroh_base::SecretKey;

/// A member's public key. It is their identity on every server.
pub type Key = [u8; 32];
/// The id of a server's first event, so a server's id proves who created it.
pub type ServerId = [u8; 32];
/// The hash of an event's signed bytes.
pub type EventId = [u8; 32];

/// Milliseconds since 1970 on this computer's clock.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Short printable form of a key or id, for showing to people.
pub fn short(bytes: &[u8; 32]) -> String {
    data_encoding::BASE32_NOPAD.encode(&bytes[..5]).to_lowercase()
}
