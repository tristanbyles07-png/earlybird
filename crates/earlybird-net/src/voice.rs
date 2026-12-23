//! Voice travels on the same connections as everything else, but as datagrams:
//! small, not resent if lost, and never stored. Copies from before voice do not
//! read datagrams, so they are unaffected.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use earlybird_core::{EventId, Key, Node, ServerId};
use serde::{Deserialize, Serialize};

/// How long after the last word of it someone is taken to still be there.
pub(crate) const PRESENCE_LIFETIME: Duration = Duration::from_secs(4);

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Datagram {
    /// "I am in this voice channel." Sent every second while true.
    Here(VoiceSpot),
    Gone,
    Audio {
        /// The start of the channel's id, so a late packet from one channel is
        /// not played in the next.
        channel: [u8; 8],
        number: u32,
        packet: Vec<u8>,
    },
    /// "My screen is on offer to this channel." Sent with `Here` while true.
    /// Copies from before screen sharing ignore this and what follows.
    Sharing {
        channel: [u8; 8],
        share: u32,
    },
    ShareOver,
    /// "Send me your screen," repeated while watching, saying how many pictures
    /// have arrived.
    Watch {
        share: u32,
        arrived: u32,
        key_wanted: bool,
    },
    Unwatch,
    /// Sound from a shared screen, for those watching it.
    ShareAudio {
        share: u32,
        number: u32,
        packet: Vec<u8>,
    },
}

/// Where someone is talking, and whether they can be heard or hear.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceSpot {
    pub server: ServerId,
    pub channel: EventId,
    pub muted: bool,
    pub deafened: bool,
}

impl VoiceSpot {
    pub(crate) fn same_channel(&self, other: &Self) -> bool {
        (self.server, self.channel) == (other.server, other.channel)
    }

    pub(crate) fn tag(&self) -> [u8; 8] {
        let mut tag = [0; 8];
        tag.copy_from_slice(&self.channel[..8]);
        tag
    }
}

/// Someone else in a voice channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoiceMember {
    pub key: Key,
    pub muted: bool,
    pub deafened: bool,
}

pub(crate) struct Presence {
    pub spot: VoiceSpot,
    pub heard: Instant,
}

/// Who is in voice, as far as we have been told.
#[derive(Default)]
pub(crate) struct VoiceBoard {
    pub mine: Option<VoiceSpot>,
    pub others: BTreeMap<Key, Presence>,
}

/// Whether `key` and we are both members of `server`.
pub(crate) fn both_members(node: &Node, server: &ServerId, key: &Key) -> bool {
    node.server(server).is_some_and(|s| s.members.contains_key(key) && s.members.contains_key(&node.me()))
}
