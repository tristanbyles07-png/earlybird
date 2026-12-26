//! Who has read what we said, and when. Whoever reads a message tells only the one who wrote it, and nobody passes that
//! on. What could not be told yet waits until the two meet. It can be turned off: then we neither tell nor hear.

use std::collections::BTreeSet;

use anyhow::Result;
use data_encoding::HEXLOWER;
use serde::{Deserialize, Serialize};

use super::Node;
use crate::{EventId, Key, Message, ServerId, ServerState, now_ms};

/// The setting for all of this.
const TELLS: &str = "reads";
/// Most that waits for one person. Those with a version that does not know of this never say that they heard.
const MOST_WAITING: usize = 200;
/// How many of the last messages of a channel are looked through for some that we have not read.
const LOOKED_THROUGH: usize = 500;
/// Most that is taken in at once.
pub const MAX_READS: usize = 500;

/// Messages that somebody has read, and when.
pub type Reads = Vec<(EventId, u64)>;

/// The start of a message's id, which is enough to tell it from the others in its channel.
type Short = [u8; 8];

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Waiting {
    place: ServerId,
    message: EventId,
    at: u64,
}

/// Which of the last messages of a channel we have read, of those said since a moment.
#[derive(Default, Serialize, Deserialize)]
struct Known {
    since: u64,
    ids: BTreeSet<Short>,
}

fn short(id: &EventId) -> Short {
    std::array::from_fn(|n| id[n])
}

/// Where it is stored which messages of a channel we have read.
fn known_key(channel: &EventId) -> String {
    format!("reads/known/{}", HEXLOWER.encode(channel))
}

/// The same, for what we have yet to tell somebody.
fn waiting_key(author: &Key) -> String {
    format!("reads/waiting/{}", HEXLOWER.encode(author))
}

/// Before the ids of a place and a message of ours: who has read it.
const SEEN: &str = "reads/seen/";

fn seen_key(place: &ServerId, message: &EventId) -> String {
    format!("{SEEN}{}/{}", HEXLOWER.encode(place), HEXLOWER.encode(message))
}

impl Node {
    /// Whether we tell others that we have read what they wrote, and hear it from them.
    pub fn tells_reads(&self) -> bool {
        self.setting(TELLS).as_deref() != Some("off")
    }

    pub fn set_tells_reads(&self, on: bool) -> Result<()> {
        self.set_setting(TELLS, if on { "on" } else { "off" })
    }

    fn stored<T: for<'a> Deserialize<'a>>(&self, key: &str) -> Option<T> {
        postcard::from_bytes(&self.store.meta_kept(key).ok()??).ok()
    }

    fn keep<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.store.set_meta_unhurried(key, &postcard::to_stdvec(value)?)
    }

    /// A server or conversation that we are in, with somebody.
    fn shared_place(&self, place: &ServerId, with: &Key) -> Option<&ServerState> {
        let ours = self.talk(place).is_some_and(|talk| talk.people().contains(&self.me()))
            || self.my_servers().contains(place);
        self.server(place).filter(|state| ours && state.members.contains_key(with))
    }

    /// Notes that we look at a channel now, with all that was said there. What was said until `before` we had read the
    /// last time, should this be the first time that it is written down. Returns whether there is something to tell.
    pub fn note_read(&self, place: ServerId, channel: EventId, before: u64) -> Result<bool> {
        let me = self.me();
        let Some(state) = self.server(&place) else { return Ok(false) };
        let messages = state.messages(&channel);
        let start = messages.len().saturating_sub(LOOKED_THROUGH);
        let theirs: Vec<_> = messages[start..].iter().filter(|message| message.author != me).collect();
        let known: Option<Known> = self.stored(&known_key(&channel));
        let first = known.is_none();
        let known = known.unwrap_or_else(|| Known { since: before + 1, ..Known::default() });
        // One that arrives late is among older ones, and still new to us.
        let is_new = |message: &&&Message| message.ts >= known.since && !known.ids.contains(&short(&message.id));
        let new: Vec<_> = theirs.iter().filter(is_new).collect();
        if new.is_empty() && !first {
            return Ok(false);
        }
        // Once some are deleted, older ones are among the last again. Those are not new.
        let since = if start == 0 { known.since } else { known.since.max(messages[start].ts) };
        self.keep(&known_key(&channel), &Known { since, ids: theirs.iter().map(|one| short(&one.id)).collect() })?;
        if !self.tells_reads() {
            return Ok(false);
        }
        let at = now_ms();
        let authors: BTreeSet<Key> = new.iter().map(|message| message.author).collect();
        for author in &authors {
            let mut waiting: Vec<Waiting> = self.stored(&waiting_key(author)).unwrap_or_default();
            let theirs = new.iter().filter(|message| message.author == *author);
            waiting.extend(theirs.map(|message| Waiting { place, message: message.id, at }));
            waiting.drain(..waiting.len().saturating_sub(MOST_WAITING));
            self.keep(&waiting_key(author), &waiting)?;
        }
        Ok(!authors.is_empty())
    }

    /// What we have read of somebody's and not told them yet, by place.
    pub fn reads_for(&self, author: &Key) -> Vec<(ServerId, Reads)> {
        if !self.tells_reads() {
            return Vec::new();
        }
        let waiting: Vec<Waiting> = self.stored(&waiting_key(author)).unwrap_or_default();
        let mut all: Vec<(ServerId, Reads)> = Vec::new();
        for Waiting { place, message, at } in waiting {
            match all.iter_mut().find(|(there, _)| *there == place) {
                Some((_, reads)) => reads.push((message, at)),
                None if self.shared_place(&place, author).is_some() => all.push((place, vec![(message, at)])),
                None => {}
            }
        }
        all
    }

    /// They have heard that we read these.
    pub fn reads_heard(&self, author: &Key, messages: &[EventId]) -> Result<()> {
        let key = waiting_key(author);
        let Some(mut waiting) = self.stored::<Vec<Waiting>>(&key) else { return Ok(()) };
        let heard: BTreeSet<&EventId> = messages.iter().collect();
        let before = waiting.len();
        waiting.retain(|one| !heard.contains(&one.message));
        match waiting.len() {
            0 => self.store.remove_meta_unhurried(&key),
            now if now == before => Ok(()),
            _ => self.keep(&key, &waiting),
        }
    }

    /// Takes in that somebody has read what we said. Returns what they need not tell again, and whether it was new.
    pub fn take_reads(&self, from: Key, place: ServerId, reads: Reads) -> Result<(Vec<EventId>, bool)> {
        let heard: Vec<EventId> = reads.iter().take(MAX_READS).map(|(id, _)| *id).collect();
        let mut new = false;
        let Some(state) = self.shared_place(&place, &from).filter(|_| self.tells_reads()) else {
            return Ok((heard, new));
        };
        let (me, now) = (self.me(), now_ms());
        for (id, at) in reads.into_iter().take(MAX_READS) {
            let Some(message) = state.message(&id).filter(|message| message.author == me && from != me) else {
                continue;
            };
            let mut seen = self.seen_by(&place, &id);
            if seen.iter().any(|(who, _)| *who == from) {
                continue;
            }
            // By their clock, but not before it was said, nor later than now.
            seen.push((from, at.min(now).max(message.ts)));
            seen.sort_by_key(|(_, at)| *at);
            self.keep(&seen_key(&place, &id), &seen)?;
            new = true;
        }
        Ok((heard, new))
    }

    /// Who has told us that they read this message of ours, the first of them first.
    pub fn seen_by(&self, place: &ServerId, message: &EventId) -> Vec<(Key, u64)> {
        self.stored(&seen_key(place, message)).unwrap_or_default()
    }

    /// Forgets who has read what is gone.
    pub(super) fn tidy_reads(&self) -> Result<()> {
        let id = |text: &str| HEXLOWER.decode(text.as_bytes()).ok()?.try_into().ok();
        for key in self.store.meta_keys(SEEN)? {
            let place = key[SEEN.len()..].split_once('/').and_then(|(place, message)| Some((id(place)?, id(message)?)));
            let there = place.and_then(|(place, message): (ServerId, EventId)| self.server(&place)?.message(&message));
            if there.is_none() {
                self.store.remove_meta_unhurried(&key)?;
            }
        }
        Ok(())
    }
}
