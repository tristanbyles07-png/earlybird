//! What is left in the mailbox for people who are away. It is locked once with a key of its own, and that key once for each
//! person it is for, so that whoever runs the mailbox can read neither. Like private messages, without forward secrecy.

use anyhow::{Result, ensure};
use iroh_base::SecretKey;
use serde::{Deserialize, Serialize};

use crate::talk::{lock, random, round_down, round_up, shared_key, unlock};
use crate::{Key, ServerId, ShareId, SignedEvent};

/// Chosen at random. The mailbox sees it.
pub type ParcelId = [u8; 16];

const FOR_ONE: &str = "earlybird 2026-12 parcel key for one person";

/// What is in a parcel. New kinds go at the end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Load {
    /// Events of private conversations.
    Letters(Vec<SignedEvent>),
    /// What whoever left it said or did on a server.
    Events { server: ServerId, events: Vec<SignedEvent> },
    /// Something shared, which is in the pieces that come with the parcel.
    File(FileLoad),
}

/// A share as one run of bytes, cut in pieces: the list of what is in it, then its files, one after the other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileLoad {
    pub share: ShareId,
    /// How long the list is, and all of it.
    pub list: u32,
    pub bytes: u64,
    /// The hash of each piece, so that nobody else can put something else in its place.
    pub pieces: Vec<[u8; 32]>,
}

impl FileLoad {
    pub fn hash(piece: &[u8]) -> [u8; 32] {
        *blake3::hash(piece).as_bytes()
    }

    /// Whether this is the piece with that number.
    pub fn is_piece(&self, number: u32, piece: &[u8]) -> bool {
        self.pieces.get(number as usize) == Some(&Self::hash(piece))
    }
}

const KNOWN_LOADS: u32 = 3;

/// What opens a parcel.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParcelKey {
    pub id: ParcelId,
    key: [u8; 32],
    /// The hash of the locked contents. So nobody else the parcel is for can put something else in it.
    contents: [u8; 32],
}

impl ParcelKey {
    /// Locks up a load. Returns what opens it, and what to leave in the mailbox.
    pub fn lock(load: &Load) -> Result<(Self, Vec<u8>)> {
        let (id, key): (ParcelId, _) = (random()?, random()?);
        let locked = lock(&key, &round_up(&postcard::to_stdvec(load)?), &id)?;
        Ok((Self { id, key, contents: *blake3::hash(&locked).as_bytes() }, locked))
    }

    /// Locks up a piece of what comes with it.
    pub fn lock_piece(&self, number: u32, piece: &[u8]) -> Result<Vec<u8>> {
        lock(&self.key, piece, &self.about(number))
    }

    /// The piece with this number, if it is the one that was left.
    pub fn open_piece(&self, load: &FileLoad, number: u32, locked: &[u8]) -> Result<Vec<u8>> {
        let piece = unlock(&self.key, locked, &self.about(number))?;
        ensure!(load.is_piece(number, &piece), "that is not the piece that was left");
        Ok(piece)
    }

    fn about(&self, piece: u32) -> Vec<u8> {
        [&self.id[..], &piece.to_le_bytes()].concat()
    }

    /// The key as only `to` can use it, who then also knows that it comes from us.
    pub fn for_one(&self, me: &SecretKey, to: &Key) -> Result<Vec<u8>> {
        let shared = shared_key(FOR_ONE, me, to, me.public().as_bytes(), to, &self.id)?;
        lock(&shared, &[self.key, self.contents].concat(), &self.id)
    }

    /// The key to a parcel that `from` left for us.
    pub fn open(me: &SecretKey, from: &Key, id: ParcelId, locked: &[u8]) -> Result<Self> {
        let shared = shared_key(FOR_ONE, me, from, from, me.public().as_bytes(), &id)?;
        let both = unlock(&shared, locked, &id)?;
        ensure!(both.len() == 64, "that is not a key");
        let (key, contents) = both.split_at(32);
        Ok(Self { id, key: key.try_into()?, contents: contents.try_into()? })
    }

    /// What is in it. Nothing if a newer version left something this one does not know.
    pub fn unlock(&self, locked: &[u8]) -> Result<Option<Load>> {
        ensure!(blake3::hash(locked).as_bytes() == &self.contents, "that is not what was left");
        let text = unlock(&self.key, locked, &self.id)?;
        let text = round_down(&text)?;
        let (kind, _) = postcard::take_from_bytes::<u32>(text)?;
        if kind >= KNOWN_LOADS {
            return Ok(None);
        }
        Ok(Some(postcard::from_bytes(text)?))
    }
}

impl std::fmt::Debug for ParcelKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ParcelKey")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> [SecretKey; 3] {
        [SecretKey::generate(), SecretKey::generate(), SecretKey::generate()]
    }

    fn load() -> Load {
        let event = SignedEvent { bytes: b"meet me at the lighthouse".to_vec(), sig: vec![5; 64] };
        Load::Events { server: [77; 32], events: vec![event] }
    }

    #[test]
    fn only_those_it_is_for_can_open_it() {
        let [ada, bo, eve] = keys();
        let (key, locked) = ParcelKey::lock(&load()).unwrap();
        let for_bo = key.for_one(&ada, bo.public().as_bytes()).unwrap();
        let opened = ParcelKey::open(&bo, ada.public().as_bytes(), key.id, &for_bo).unwrap();
        assert_eq!(opened.unlock(&locked).unwrap(), Some(load()));
        assert!(ParcelKey::open(&eve, ada.public().as_bytes(), key.id, &for_bo).is_err());
        // Nor can Eve say it comes from her.
        assert!(ParcelKey::open(&bo, eve.public().as_bytes(), key.id, &for_bo).is_err());
    }

    #[test]
    fn nothing_readable_is_outside() {
        let [ada, bo, _] = keys();
        let (key, locked) = ParcelKey::lock(&load()).unwrap();
        let outside = [locked, key.for_one(&ada, bo.public().as_bytes()).unwrap()].concat();
        let holds = |text: &[u8]| outside.windows(text.len()).any(|part| part == text);
        assert!(!holds(b"lighthouse") && !holds(&[77; 8]) && !holds(&key.key));
    }

    #[test]
    fn a_parcel_cannot_be_passed_off_as_another() {
        let [ada, bo, _] = keys();
        let (one, locked) = ParcelKey::lock(&load()).unwrap();
        let (other, others) = ParcelKey::lock(&Load::Letters(Vec::new())).unwrap();
        let for_bo = one.for_one(&ada, bo.public().as_bytes()).unwrap();
        assert!(ParcelKey::open(&bo, ada.public().as_bytes(), other.id, &for_bo).is_err());
        assert!(one.unlock(&others).is_err());
        let mut altered = locked;
        altered[40] ^= 1;
        assert!(one.unlock(&altered).is_err());
        // Also by someone who has the key, as everyone it is for does.
        let forged = lock(&one.key, &round_up(b"\x00\x00"), &one.id).unwrap();
        assert!(one.unlock(&forged).is_err());
    }

    #[test]
    fn pieces_stay_in_their_places() {
        let pieces = [b"the first".to_vec(), b"another".to_vec()];
        let hashes = pieces.iter().map(|piece| *blake3::hash(piece).as_bytes()).collect();
        let load = FileLoad { share: [3; 32], list: 4, bytes: 16, pieces: hashes };
        let (key, _) = ParcelKey::lock(&Load::File(load.clone())).unwrap();
        let locked = [key.lock_piece(0, &pieces[0]).unwrap(), key.lock_piece(1, &pieces[1]).unwrap()];
        assert_eq!(key.open_piece(&load, 1, &locked[1]).unwrap(), pieces[1]);
        assert!(key.open_piece(&load, 0, &locked[1]).is_err());
        // Someone else it is for has the key too.
        assert!(key.open_piece(&load, 0, &key.lock_piece(0, b"a virus").unwrap()).is_err());
        assert!(key.open_piece(&load, 2, &key.lock_piece(2, b"more").unwrap()).is_err());
    }

    #[test]
    fn what_a_newer_version_leaves_is_no_error() {
        let id = [1; 16];
        let locked = lock(&[2; 32], &round_up(&[9, 1, 2, 3]), &id).unwrap();
        let key = ParcelKey { id, key: [2; 32], contents: *blake3::hash(&locked).as_bytes() };
        assert_eq!(key.unlock(&locked).unwrap(), None);
    }
}
