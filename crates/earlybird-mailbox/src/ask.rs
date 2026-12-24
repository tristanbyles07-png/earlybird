//! What the mailbox is asked, and what it answers. New kinds go at the end: copies that are out there use these.

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::{FRESH_MS, Key, ParcelId};

const DOMAIN: &[u8] = b"earlybird/mailbox/1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Leaves a parcel. `to` has its key, locked for each person.
    Leave {
        id: ParcelId,
        to: Vec<(Key, Vec<u8>)>,
        contents: Vec<u8>,
    },
    /// Announces one with pieces of a file, `bytes` in all, which follow.
    LeaveFile {
        id: ParcelId,
        to: Vec<(Key, Vec<u8>)>,
        contents: Vec<u8>,
        pieces: u32,
        bytes: u64,
    },
    /// Comes with a piece.
    Put {
        id: ParcelId,
        piece: u32,
        bytes: u32,
        sha256: [u8; 32],
    },
    /// Every piece is there: now others may see it.
    Finish {
        id: ParcelId,
    },
    /// Has a parcel of ours wait for more people.
    AlsoFor {
        id: ParcelId,
        to: Vec<(Key, Vec<u8>)>,
    },
    /// What waits for us, the oldest first.
    Waiting,
    /// What is in one, besides pieces.
    Open {
        id: ParcelId,
    },
    Get {
        id: ParcelId,
        piece: u32,
    },
    /// We have these.
    Collected {
        ids: Vec<ParcelId>,
    },
    /// We left these, and want them gone.
    TakeBack {
        ids: Vec<ParcelId>,
    },
    /// Which of these, that we left, still wait, and for whom.
    StillThere {
        ids: Vec<ParcelId>,
    },
    /// These people may leave things too.
    Vouch {
        people: Vec<Key>,
    },
    /// Which of these people look here. Those with an old version do not.
    Known {
        people: Vec<Key>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Done,
    /// There is no room for that now.
    Full,
    /// Nobody has vouched for you.
    NotLetIn,
    /// There is no such parcel, or it is not yours to touch.
    Gone,
    /// Your clock is off: this is the time.
    Clock(u64),
    /// That makes no sense, and will not if asked again.
    Refused(String),
    /// And whether whoever asks may leave things.
    Waiting {
        parcels: Vec<Waiting>,
        let_in: bool,
    },
    Contents(Vec<u8>),
    StillThere(Vec<Left>),
    Known(Vec<Key>),
}

/// A parcel for whoever asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub id: ParcelId,
    pub from: Key,
    /// Its key, locked for whoever asked.
    pub key: Vec<u8>,
    pub pieces: u32,
    pub bytes: u64,
    pub left_ms: u64,
}

/// A parcel that whoever asked left, and who has not collected it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    pub id: ParcelId,
    pub waiting: Vec<Key>,
    /// Whether all of it has arrived, and which pieces have.
    pub whole: bool,
    pub pieces: Vec<u32>,
}

/// Something asked, signed by whoever asks.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Signed {
    pub key: Key,
    pub at_ms: u64,
    /// An `Ask`, as bytes.
    pub ask: Vec<u8>,
    pub sig: Vec<u8>,
}

impl Signed {
    /// What the signature is over.
    pub fn input(at_ms: u64, ask: &[u8]) -> Vec<u8> {
        [DOMAIN, &at_ms.to_le_bytes(), ask].concat()
    }

    /// `sign` is given what to sign.
    pub fn new(key: Key, at_ms: u64, ask: &Ask, sign: impl FnOnce(&[u8]) -> Vec<u8>) -> anyhow::Result<Self> {
        let ask = postcard::to_stdvec(ask)?;
        let sig = sign(&Self::input(at_ms, &ask));
        Ok(Self { key, at_ms, ask, sig })
    }

    /// What is asked, if it was `key` who asks, and just now. A copy of it sent again does no harm: everything that can be
    /// asked comes to the same the second time.
    pub fn check(&self, now_ms: u64) -> Result<Ask, Answer> {
        let refused = |why: &str| Answer::Refused(why.into());
        let key = VerifyingKey::from_bytes(&self.key).map_err(|_| refused("that is not a key"))?;
        let sig = Signature::from_slice(&self.sig).map_err(|_| refused("that is not a signature"))?;
        key.verify_strict(&Self::input(self.at_ms, &self.ask), &sig).map_err(|_| refused("not signed by them"))?;
        if self.at_ms.abs_diff(now_ms) > FRESH_MS {
            return Err(Answer::Clock(now_ms));
        }
        postcard::from_bytes(&self.ask).map_err(|_| refused("not something this mailbox knows"))
    }
}
