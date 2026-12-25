//! How much we take in from others, so that nobody can fill our disk. What is refused is neither kept nor passed on. It
//! is asked for again once there is room, so copies still come to the same.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::sync::VersionVector;
use super::{Node, ServerData};
use crate::event::Checked;
use crate::share::free_space;
use crate::{Key, ServerId, SignedEvent, now_ms};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// What an event takes besides its own bytes, here and in memory.
const EACH_EVENT: u64 = 500;
/// More than any one event counts for.
const LARGEST: u64 = 32 * 1024;
/// How long to ask nobody for more of someone whose events were refused.
const REST_MS: u64 = 60 * 60 * 1000;
/// How long a look at the disk counts.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// Stands for the conversations, which count together.
pub(super) const CONVERSATIONS: ServerId = [0; 32];
/// Stands for everyone who was never on a server: whoever wants to can make up any number of them.
const STRANGERS: Key = [0; 32];

/// All in bytes.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    /// What one person may have on one server. That is several hundred messages a day, for many years.
    pub each: u64,
    /// What all those may have together who were never on it.
    pub strangers: u64,
    /// What one person may send of a day's news. That is tens of thousands of messages.
    pub a_day: u64,
    /// What the pictures of one server may take.
    pub pictures: u64,
    /// What stays free on the disk.
    pub spare: u64,
}

impl Default for Limits {
    fn default() -> Self {
        const MB: u64 = 1024 * 1024;
        Self { each: 128 * MB, strangers: 16 * MB, a_day: 16 * MB, pictures: 256 * MB, spare: 512 * MB }
    }
}

pub(super) struct Gate {
    pub limits: Limits,
    dir: PathBuf,
    looked: Cell<Option<(Instant, bool)>>,
    /// What is left of someone's day, and when that was.
    left: HashMap<(ServerId, Key), (u64, u64)>,
    /// When something of someone's was last refused.
    refused: HashMap<(ServerId, Key), u64>,
}

/// What an event counts for.
pub(super) fn weight(event: &SignedEvent) -> u64 {
    (event.bytes.len() + event.sig.len()) as u64 + EACH_EVENT
}

impl Gate {
    pub fn new(dir: &Path) -> Self {
        Self {
            limits: Limits::default(),
            dir: dir.to_owned(),
            looked: Cell::new(None),
            left: HashMap::new(),
            refused: HashMap::new(),
        }
    }

    /// Whether the disk has no room for more from others. What we write ourselves is still kept.
    pub fn is_full(&self) -> bool {
        if let Some((at, full)) = self.looked.get()
            && at.elapsed() < LOOK_AGAIN
        {
            return full;
        }
        // If Windows does not say, writing will.
        let full = free_space(&self.dir).is_ok_and(|free| free < self.limits.spare);
        self.looked.set(Some((Instant::now(), full)));
        full
    }

    /// As if a day had passed.
    #[cfg(test)]
    pub fn next_day(&mut self) {
        self.looked.set(None);
        self.left.clear();
        self.refused.clear();
    }

    fn left_of_day(&self, place: ServerId, who: Key, now: u64) -> u64 {
        let all = self.limits.a_day;
        let Some((left, at)) = self.left.get(&(place, who)) else { return all };
        let passed = now.saturating_sub(*at).min(DAY_MS);
        (left + all * passed / DAY_MS).min(all)
    }

    /// Whether someone who has `kept` here may add this much, dated `ts`. If so, it is taken off their day.
    pub fn takes(&mut self, place: ServerId, who: Key, kept: u64, most: u64, (ts, size): (u64, u64)) -> bool {
        let now = now_ms();
        let left = self.left_of_day(place, who, now);
        // What is older may be the history of years, all at once.
        let news = ts.saturating_add(DAY_MS) >= now;
        if kept + size > most || (news && left < size) {
            self.refused.insert((place, who), now);
            return false;
        }
        if news {
            self.left.insert((place, who), (left - size, now));
        }
        true
    }

    /// Whether to ask others for more from someone.
    fn may_ask(&self, place: ServerId, who: Key, kept: u64, most: u64) -> bool {
        let lately = self.refused.get(&(place, who)).is_some_and(|at| at.saturating_add(REST_MS) > now_ms());
        !lately && kept + LARGEST <= most
    }
}

impl ServerData {
    /// Whether they are or were on this server. Before it is founded, everything in it is still to come.
    fn knows(&self, who: &Key) -> bool {
        !self.state.is_founded() || self.state.names.contains_key(who)
    }

    fn kept_of(&self, who: &Key) -> u64 {
        self.numbers.get(who).map_or(0, |numbers| numbers.size)
    }

    fn kept_of_strangers(&self) -> u64 {
        self.numbers.iter().filter(|(who, _)| !self.knows(who)).map(|(_, numbers)| numbers.size).sum()
    }
}

impl Node {
    /// Whether the disk is too full to take anything in from others.
    pub fn is_full(&self) -> bool {
        self.gate.is_full()
    }

    /// Leaves out what is over the limits. Returns whose that was.
    pub(super) fn limit(&mut self, server: &ServerId, events: &mut Vec<Checked>) -> BTreeSet<Key> {
        let me = self.me();
        let mut over = BTreeSet::new();
        let Some(data) = self.servers.get(server) else { return over };
        if events.is_empty() {
            return over;
        }
        if self.gate.is_full() {
            events.clear();
            return over;
        }
        let Limits { each, strangers, .. } = self.gate.limits;
        let mut kept: HashMap<Key, u64> = HashMap::from([(STRANGERS, data.kept_of_strangers())]);
        let gate = &mut self.gate;
        events.retain(|Checked { body, event, .. }| {
            let author = body.author;
            if author == me {
                return true;
            }
            let (who, most) = if data.knows(&author) { (author, each) } else { (STRANGERS, strangers) };
            let size = weight(event);
            let kept = kept.entry(who).or_insert_with(|| data.kept_of(&author));
            // Nothing after a gap: the rest of theirs comes with what was left out.
            let takes = !over.contains(&author) && gate.takes(*server, who, *kept, most, (body.ts, size));
            if takes {
                *kept += size;
            } else {
                over.insert(author);
            }
            takes
        });
        over
    }

    /// What to tell `peer` that we have, so that they send the rest. Of someone who is over the limits we claim to have
    /// everything, or it would be sent for nothing twice a minute.
    pub fn have(&self, server: &ServerId, peer: &Key) -> VersionVector {
        let mut have = self.vector(server);
        let Some(data) = self.servers.get(server) else { return have };
        let (me, full) = (self.me(), self.gate.is_full());
        let Limits { each, strangers, .. } = self.gate.limits;
        let of_strangers = data.kept_of_strangers();
        for (author, number) in &mut have {
            // They count on hearing how much of their own we have, and so do we.
            if *author == me || author == peer {
                continue;
            }
            let more = if data.knows(author) {
                self.gate.may_ask(*server, *author, data.kept_of(author), each)
            } else {
                self.gate.may_ask(*server, STRANGERS, of_strangers, strangers)
            };
            if full || !more {
                *number = u64::MAX;
            }
        }
        have
    }

    /// Whether an event of a conversation is within the limits.
    pub(super) fn takes_letter(&mut self, author: Key, known: bool, ts: u64, event: &SignedEvent) -> bool {
        if author == self.me() {
            return true;
        }
        let Limits { each, strangers, .. } = self.gate.limits;
        let sizes = &self.talks.sizes;
        let (who, kept, most) = if known {
            (author, sizes.get(&author).copied().unwrap_or(0), each)
        } else {
            let contacts = self.contacts();
            let others = sizes.iter().filter(|(who, _)| !contacts.contains(*who));
            (STRANGERS, others.map(|(_, size)| size).sum(), strangers)
        };
        self.gate.takes(CONVERSATIONS, who, kept, most, (ts, weight(event)))
    }
}
