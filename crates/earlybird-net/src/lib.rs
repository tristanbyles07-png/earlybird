//! Peer-to-peer syncing. Copies connect straight to each other with iroh, which
//! identifies both ends by their keys and encrypts what passes between them.
#![forbid(unsafe_code)]

mod book;
mod client;
#[cfg(test)]
mod compat;
mod files;
mod guest;
#[cfg(test)]
mod homes;
mod hub;
mod line;
mod mail;
mod outbox;
mod pacing;
mod picture;
mod screen;
pub mod update;
mod voice;
mod wire;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use earlybird_core::{
    FriendNews, Key, Node, PictureId, PutOut, ServerId, ShareId, Shared as SharedFiles, SignedEvent, VideoFrame,
};
use iroh::EndpointAddr;

pub use client::Away;
pub use client::Client;
pub use files::{Download, DownloadNow, DownloadState};
pub use guest::Visiting;
pub use mail::Mailbox;
pub use screen::Ask;
pub use voice::{Mood, Status, VoiceMember, VoiceSpot};
pub use wire::InviteCode;

/// How long a new invite works.
const INVITE_LIFETIME_MS: u64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Anywhere. Uses iroh's public relays and address lookup to find each
    /// other, then connects directly where the two networks allow it.
    Internet,
    /// This computer only, nothing contacted outside it. For testing.
    ThisComputer,
    /// The same, by another kind of address: the two cannot reach each other except along a line between them.
    #[cfg(test)]
    OtherHome,
}

#[derive(Debug, Clone)]
pub enum Update {
    /// Messages, members or who is online changed.
    Changed,
    /// We are now a member of this server.
    Joined(ServerId),
    /// More of a shared folder has arrived, or someone started or stopped fetching one of ours.
    Files,
    /// Someone in our voice channel, or we ourselves, played this soundboard sound.
    Sound(PictureId),
    /// Someone asks to be our friend, or has agreed to be.
    Friend(Key, FriendNews),
    /// We are no longer let into the call we were a guest in.
    VisitOver,
    /// The disk is too full to take anything in from others, or no longer is.
    DiskFull(bool),
    /// Someone sends more on a server than we take in for now. Said once.
    TooMuch(ServerId, Key),
}

pub(crate) enum Command {
    Publish {
        server: ServerId,
        events: Vec<SignedEvent>,
    },
    /// There is something new in a conversation.
    Letters,
    /// We have read something.
    Reads,
    /// What we want from others changed.
    Resync,
    /// Tell others where we are in voice.
    Voice,
    /// Tell everyone our status.
    Status,
    /// Play a soundboard sound to our voice channel.
    Sound(PictureId),
    /// Send these pictures to whoever watches the share with this id.
    Share {
        share: u32,
        pictures: async_channel::Receiver<Arc<VideoFrame>>,
    },
    /// Tell those in voice that our share has ended.
    ShareOver,
    /// Ask at once to be sent the screen we are now watching.
    Watching,
    Unwatch(Key),
    /// Leave a short invite in the address book, and answer with its text.
    LeaveInvite {
        server: ServerId,
        answer: async_channel::Sender<Result<String>>,
    },
    /// Leave our friend code in the address book, or a new one, and answer with its text.
    FriendCode {
        fresh: bool,
        answer: async_channel::Sender<Result<String>>,
    },
    /// Ask whoever this friend code leads to.
    AskFriend {
        text: String,
        words: String,
        answer: async_channel::Sender<Result<Key>>,
    },
    /// How things stand with someone has changed.
    Friend(Key),
    /// Our name or pictures have changed.
    Looks,
    /// There may be a download to start.
    Files,
    /// Remove what is left of a download that was given up, once nothing writes there.
    /// Sees whether there is something to fetch.
    Look,
    /// Moves something that came by itself into a folder.
    Save {
        id: ShareId,
        folder: PathBuf,
        answer: async_channel::Sender<Result<PathBuf>>,
    },
    ClearParts {
        what: SharedFiles,
        into: PathBuf,
        busy: Arc<tokio::sync::Mutex<()>>,
    },
    /// Look up what a short invite stands for.
    ReadInvite {
        text: String,
        answer: async_channel::Sender<Result<InviteCode>>,
    },
    /// Leave an invitation to the call we are in, and answer with its text.
    InviteGuest {
        answer: async_channel::Sender<Result<String>>,
    },
    /// Use such an invitation.
    Visit {
        text: String,
        answer: async_channel::Sender<Result<Visiting>>,
    },
    /// We have left the call we were a guest in.
    EndVisit(Box<guest::Visit>),
    PutOut(Box<PutOut>),
    Stop,
}

/// What the screens and the network both use.
pub(crate) struct Shared {
    node: Mutex<Node>,
    online: Mutex<BTreeSet<Key>>,
    /// Our address, as invite codes carry it.
    address: Mutex<Option<EndpointAddr>>,
    voice: Mutex<voice::VoiceBoard>,
    screen: Mutex<screen::ScreenBoard>,
    status: Mutex<voice::StatusBoard>,
    files: Mutex<files::Board>,
    /// For files that come by themselves.
    files_dir: PathBuf,
    guests: Mutex<guest::Board>,
    mail: Mutex<hub::MailBoard>,
}

impl Shared {
    pub fn save_downloads(&self) -> Result<()> {
        // Not both locks at once.
        let downloads = postcard::to_stdvec(&lock(&self.files).downloads())?;
        lock(&self.node).set_downloads(&downloads)
    }
}

/// 20 ms of our voice: its number, the packet, and a smaller one for those whose connection is weak, if there is one.
pub type Said = (u32, Vec<u8>, Option<Vec<u8>>);

/// Audio on its way in and out.
pub(crate) struct AudioQueues {
    /// (who, number, packet) from the others in our voice channel.
    pub heard: async_channel::Sender<(Key, u32, Vec<u8>)>,
    /// Our own, to send them.
    pub said: async_channel::Receiver<Said>,
    /// (number, packet) of the sound of the screen we are watching.
    pub share_heard: async_channel::Sender<(u32, Vec<u8>)>,
    /// (number, packet) of our shared screen's sound, to send to those watching.
    pub share_said: async_channel::Receiver<(u32, Vec<u8>)>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
