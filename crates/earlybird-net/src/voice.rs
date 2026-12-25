//! Voice travels on the same connections as everything else, but as datagrams:
//! small, not resent if lost, and never stored. Copies from before voice do not
//! read datagrams, so they are unaffected.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use earlybird_core::{AssetKind, EventId, Key, Node, PictureId, ServerId};
use serde::{Deserialize, Serialize};

use crate::line::Line;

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
    /// Someone in the channel plays a soundboard sound, which everyone has already. Sent a few times over, with a number
    /// of its own to know them by, as datagrams get lost.
    Sound {
        channel: [u8; 8],
        sound: PictureId,
        number: u32,
    },
    /// What its sender wants others to know they are doing. Sent to everyone connected, now and then.
    Status(Status),
    /// Whether its sender can be reached. Sent with `Status`; copies from before it ignore this.
    Mood(Mood),
}

/// Whether someone can be reached. Those who never say are taken to be there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mood {
    #[default]
    Here,
    Away,
    /// They do not want to be disturbed.
    Busy,
}

/// What someone says they are doing. It is never stored, and gone soon after they are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// In their own words.
    pub words: String,
    pub playing: Option<String>,
    pub listening: Option<String>,
}

impl Status {
    /// Longest any part of it may be.
    const MAX_CHARS: usize = 100;

    /// Cut to length, without anything that cannot be shown.
    pub(crate) fn tidy(self) -> Self {
        let tidy = |text: String| -> String {
            text.chars().filter(|c| !c.is_control()).take(Self::MAX_CHARS).collect::<String>().trim().to_owned()
        };
        let some = |text: Option<String>| text.map(tidy).filter(|text| !text.is_empty());
        Self { words: tidy(self.words), playing: some(self.playing), listening: some(self.listening) }
    }

    /// The part to show where there is room for one line.
    pub fn line(&self) -> Option<String> {
        if !self.words.is_empty() {
            return Some(self.words.clone());
        }
        let playing = self.playing.as_ref().map(|game| format!("Playing {game}"));
        playing.or_else(|| self.listening.as_ref().map(|song| format!("♪ {song}")))
    }
}

/// How long someone's status lasts without hearing it again.
pub(crate) const STATUS_LIFETIME: Duration = Duration::from_secs(25);

/// Ours, and what others last said of themselves.
#[derive(Default)]
pub(crate) struct StatusBoard {
    pub mine: Status,
    pub mood: Mood,
    pub moods: BTreeMap<Key, (Mood, Instant)>,
    pub others: BTreeMap<Key, (Status, Instant)>,
}

impl StatusBoard {
    pub fn forget(&mut self, key: &Key) {
        self.others.remove(key);
        self.moods.remove(key);
    }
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
    /// How well our voice gets to each person in our channel.
    pub lines: BTreeMap<Key, Line>,
    /// The last soundboard sound from each person, and when it came.
    pub sounds: BTreeMap<Key, (u32, Instant)>,
}

/// Whether `sound` is on the server's soundboard.
pub(crate) fn on_board(node: &Node, server: &ServerId, sound: &PictureId) -> bool {
    node.server(server).is_some_and(|s| s.assets_of(AssetKind::Sound).any(|asset| asset.file == *sound))
}

/// Whether `key` and we are both members of `server`.
pub(crate) fn both_members(node: &Node, server: &ServerId, key: &Key) -> bool {
    node.server(server).is_some_and(|s| s.members.contains_key(key) && s.members.contains_key(&node.me()))
}
