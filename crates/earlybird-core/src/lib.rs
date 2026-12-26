//! Earlybird's core: identities, signed events, the rules that turn events
//! into a server, and each member's local copy. No networking and no UI here.

mod asset;
mod automod;
mod backup;
mod bird;
mod event;
mod guest;
mod history;
mod invite;
mod key_lock;
mod media;
mod node;
mod parcel;
mod picture;
pub mod priority;
mod role;
pub mod share;
mod state;
mod store;
mod tag;
mod talk;
mod ticket;

pub use asset::{Asset, AssetKind, Custom, Piece, files_shared_in, pieces, valid_asset_name};
pub use automod::AutoMod;
pub use backup::{Backup, MIN_PASSPHRASE_CHARS};
pub use bird::{Bird, Part};
pub use event::{Action, Body, Checked, Gathering, SignedEvent};
pub use guest::{GUEST_LIFETIME_MS, GuestPass, PutOut};
pub use invite::Invite;
pub use media::VideoFrame;
pub use node::{
    Archive, Card, CheckedLetters, CheckedLoad, Delivery, FileParcel, Friend, FriendCode, FriendNews, Friended,
    Friending, Ingested, Lacks, Leaving, LeftInvite, Letter, Look, MAX_ARCHIVE_BYTES, MAX_READS, Node, Reads, Standing,
    Taken, VersionVector,
};
pub use parcel::{FileLoad, Load, ParcelId, ParcelKey};
pub use picture::{MAX_PICTURE_BYTES, PictureId, Pictures, picture_id};
pub use role::{Power, Role, RoleInfo};
pub use share::{Gathered, ShareId, Shared};
pub use state::{Channel, ChannelKind, Deleted, MAX_REPLIES, Member, Message, Rank, Scheduled, ServerState};
pub use tag::{Tag, tags_in};
pub use talk::{MAX_PEOPLE, Talk, TalkId};
pub use ticket::{FriendCard, Ticket, TicketKind, TicketProof, codes_in};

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
