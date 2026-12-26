//! What to leave in the mailbox, for whom, and what is there. Whoever says something leaves it for each person who should
//! have it and is not known to. That it was left does not mean it arrived: it goes to them once more when we meet.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::copy::ServerData;
use super::kept::Handed;
use super::{CheckedLetters, Ingested, Letter, Node};
use crate::parcel::{Load, ParcelId};
use crate::store::Store;
use crate::talk::Talk;
use crate::{Action, Checked, EventId, Key, ServerId, ShareId, SignedEvent, now_ms};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// How long we count on a parcel to be there: a day less than the mailbox keeps it.
pub(super) const KEEP_MS: u64 = 29 * DAY_MS;
/// How long after it was said something is still left again.
const AGAIN_MS: u64 = 90 * DAY_MS;
/// The most in one parcel, before locking.
const MAX_LOAD: usize = 180 * 1024;
/// Most people one parcel is for.
const MAX_PEOPLE: usize = 200;
/// When this copy first knew of the mailbox. What was said before is not left there.
const SINCE: &str = "mail/since";
/// Set if nothing is to be left.
const OFF: &str = "mail/off";

/// A parcel of ours that is, or was, in the mailbox.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Left {
    at: u64,
    /// The server its events are from, if not from conversations.
    server: Option<ServerId>,
    items: Vec<EventId>,
    /// For whom it waits.
    waiting: BTreeSet<Key>,
    /// Who has collected it.
    collected: BTreeSet<Key>,
}

impl Left {
    fn forget(&mut self, who: &Key) {
        self.waiting.remove(who);
        self.collected.remove(who);
    }
}

#[derive(Default)]
pub(crate) struct Mail {
    /// How many of our events on a server someone last told us they have.
    known: BTreeMap<ServerId, BTreeMap<Key, u64>>,
    pub(super) left: BTreeMap<ParcelId, Left>,
    /// The parcels each event is in.
    pub(super) parcels: HashMap<EventId, Vec<ParcelId>>,
    pub(super) since: u64,
    /// Who has the files we share.
    pub(super) files: BTreeMap<ShareId, Handed>,
}

/// Where something is for one person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Nowhere,
    Waiting,
    Collected,
}

impl Mail {
    pub fn open(store: &Store) -> Result<Self> {
        let since = store.meta(SINCE)?.and_then(|bytes| Some(u64::from_le_bytes(bytes.try_into().ok()?)));
        let since = match since {
            Some(since) => since,
            None => {
                let now = now_ms();
                store.set_meta(SINCE, &now.to_le_bytes())?;
                now
            }
        };
        let mut mail = Self { since, files: store.handed()?, ..Self::default() };
        for (server, person, number) in store.known()? {
            mail.known.entry(server).or_default().insert(person, number);
        }
        for (id, left) in store.left()? {
            mail.add(id, left);
        }
        Ok(mail)
    }

    fn add(&mut self, id: ParcelId, left: Left) {
        for item in &left.items {
            self.parcels.entry(*item).or_default().push(id);
        }
        self.left.insert(id, left);
    }

    fn remove(&mut self, id: &ParcelId) {
        for item in self.left.remove(id).into_iter().flat_map(|left| left.items) {
            if let Some(parcels) = self.parcels.get_mut(&item) {
                parcels.retain(|parcel| parcel != id);
                if parcels.is_empty() {
                    self.parcels.remove(&item);
                }
            }
        }
    }

    pub(super) fn place(&self, item: &EventId, who: &Key) -> Place {
        let parcels = self.parcels.get(item).into_iter().flatten().filter_map(|id| self.left.get(id));
        parcels.fold(Place::Nowhere, |place, left| match place {
            Place::Collected => place,
            _ if left.collected.contains(who) => Place::Collected,
            _ if left.waiting.contains(who) => Place::Waiting,
            _ => place,
        })
    }
}

/// What someone lacks, and is not in the mailbox for them.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lacks {
    letters: Vec<EventId>,
    events: BTreeMap<ServerId, Vec<EventId>>,
}

impl Lacks {
    /// The servers they lack something of.
    pub fn servers(&self) -> impl Iterator<Item = &ServerId> {
        self.events.keys()
    }
}

/// Something to leave.
#[derive(Clone, Debug)]
pub struct Leaving {
    pub to: Vec<Key>,
    pub load: Load,
    server: Option<ServerId>,
    items: Vec<EventId>,
}

/// A load whose signatures have been checked, which takes a while and needs nothing of ours.
pub enum CheckedLoad {
    Letters(CheckedLetters),
    Events {
        server: ServerId,
        events: Vec<Checked>,
    },
    /// Files are not taken in here.
    File,
}

impl CheckedLoad {
    pub fn new(load: Load, me: Key) -> Self {
        match load {
            Load::Letters(events) => {
                let letters = events.into_iter().map(|event| Letter { event, to: vec![me] }).collect();
                Self::Letters(CheckedLetters::new(letters))
            }
            Load::Events { server, events } => Self::Events { server, events: Checked::all(events) },
            Load::File(_) => Self::File,
        }
    }
}

/// What became of a parcel.
#[derive(Debug)]
pub enum Taken {
    /// Something new in conversations.
    Letters,
    /// Something new on a server.
    Events(ServerId, Ingested),
    /// We had all of it.
    Known,
    /// From someone we do not know. We may yet hear that they joined.
    Unknown,
    /// Not for us any more.
    Unwanted,
}

impl Node {
    /// Whether to leave things in the mailbox.
    pub fn leaves_mail(&self) -> bool {
        self.store.meta_kept(OFF).ok().flatten().is_none()
    }

    pub fn set_leaves_mail(&self, on: bool) -> Result<()> {
        if on { self.store.remove_meta(OFF) } else { self.store.set_meta(OFF, &[]) }
    }

    /// `person` says how many of our events on a server they have.
    pub fn note_known(&mut self, server: &ServerId, person: Key, number: u64) -> Result<()> {
        let known = self.mail.known.entry(*server).or_default();
        if known.insert(person, number) != Some(number) {
            self.store.set_known(server, &person, number)?;
        }
        // Collected, and yet not there: they have lost it, as with a disk that broke.
        let Some(data) = self.servers.get(server) else { return Ok(()) };
        let lost = |left: &Left| {
            let beyond = |item| data.events.body(item).is_some_and(|body| body.seq > number);
            left.server == Some(*server) && left.collected.contains(&person) && left.items.iter().any(beyond)
        };
        for (id, left) in self.mail.left.iter_mut().filter(|(_, left)| lost(left)) {
            left.forget(&person);
            self.store.set_left(id, left)?;
        }
        Ok(())
    }

    /// Forgets parcels that no longer matter: whoever they were for has it all, or they have lapsed.
    pub fn tidy_mail(&mut self, now: u64) -> Result<()> {
        let Self { mail, talks, servers, store, .. } = self;
        let mut gone = Vec::new();
        for (id, left) in &mut mail.left {
            let lapsed = left.at.saturating_add(KEEP_MS) <= now;
            let lacks = |item: &EventId, who: &Key| match &left.server {
                None => talks.owed.get(item).is_some_and(|owed| owed.contains(who)),
                Some(server) => {
                    let known = mail.known.get(server).and_then(|known| known.get(who)).copied().unwrap_or(0);
                    let body = servers.get(server).and_then(|data| data.events.body(item));
                    body.is_some_and(|body| body.seq > known)
                }
            };
            let done = |who: &&Key| {
                (lapsed && !left.collected.contains(*who)) || !left.items.iter().any(|item| lacks(item, who))
            };
            let done: Vec<Key> = left.waiting.iter().chain(&left.collected).filter(done).copied().collect();
            done.iter().for_each(|who| left.forget(who));
            if left.at.saturating_add(AGAIN_MS) <= now || (left.waiting.is_empty() && left.collected.is_empty()) {
                gone.push(*id);
            } else if !done.is_empty() {
                store.set_left(id, left)?;
            }
        }
        for id in gone {
            mail.remove(&id);
            store.remove_left(&id)?;
        }
        Ok(())
    }

    /// Everyone who may lack something of ours that does not wait for them in the mailbox. That includes those who are
    /// here: we only know they have something once they say so.
    pub fn lacking(&self, now: u64) -> BTreeMap<Key, Lacks> {
        let mut lacking: BTreeMap<Key, Lacks> = BTreeMap::new();
        if !self.leaves_mail() {
            return lacking;
        }
        let old = now.saturating_sub(AGAIN_MS);
        let me = self.me();
        let mut letters = Vec::new();
        for (id, owed) in &self.talks.owed {
            let Some(talk) = self.talks.of_event(id) else { continue };
            let (Some(place), Some(body)) = (talk.events.place(id), talk.events.body(id)) else { continue };
            if place.0 <= old {
                continue;
            }
            for who in owed.iter().filter(|who| self.mail.place(id, who) == Place::Nowhere) {
                if body.author == me || talk.brought_in(who).is_some_and(|(by, at)| by == me && place < at) {
                    letters.push((place, *who));
                }
            }
        }
        letters.sort();
        for ((_, id), who) in letters {
            lacking.entry(who).or_default().letters.push(id);
        }
        for (server, data) in self.servers.iter().filter(|(_, data)| !data.arriving) {
            self.lacking_on(server, data, old, &mut lacking);
        }
        lacking
    }

    fn lacking_on(&self, server: &ServerId, data: &ServerData, old: u64, lacking: &mut BTreeMap<Key, Lacks>) {
        let me = self.me();
        let recent = data.events.iter_ids().rev().take_while(|((ts, _), _)| *ts > old);
        let mut ours: Vec<_> = recent.filter(|(_, body)| body.author == me).collect();
        ours.reverse();
        let left = ours.last().is_some_and(|(_, body)| matches!(body.action, Action::Leave | Action::DeleteServer));
        if ours.is_empty() || !(left || data.state.members.contains_key(&me)) {
            return;
        }
        // Up to which of ours each of them may have.
        let mut people: BTreeMap<Key, u64> = BTreeMap::new();
        for (_, body) in &ours {
            if let Some(removal) = body.action.removal() {
                people.insert(removal.member, body.seq);
            }
        }
        let told = data.state.deleted.iter().filter(|deleted| deleted.by == me).flat_map(|deleted| &deleted.people);
        people.extend(data.state.members.keys().chain(told).map(|key| (*key, u64::MAX)));
        people.remove(&me);
        let known = self.mail.known.get(server);
        for (who, until) in people {
            let has = known.and_then(|known| known.get(&who)).copied();
            // Someone we never met got the rest from whoever let them in.
            let joined = data.joins.get(&who).map_or(0, |(ts, _)| ts.saturating_sub(KEEP_MS));
            let since = self.mail.since.max(joined);
            let lacks = ours.iter().filter(|((ts, id), body)| {
                body.seq <= until
                    && has.map_or(*ts >= since, |has| body.seq > has)
                    && self.mail.place(id, &who) == Place::Nowhere
            });
            let lacks: Vec<EventId> = lacks.map(|((_, id), _)| *id).collect();
            if !lacks.is_empty() {
                lacking.entry(who).or_default().events.insert(*server, lacks);
            }
        }
    }

    /// Makes loads of what people lack. What several lack goes in one.
    pub fn pack(&self, lacking: BTreeMap<Key, Lacks>) -> Vec<Leaving> {
        let mut same: BTreeMap<(Option<ServerId>, Vec<EventId>), Vec<Key>> = BTreeMap::new();
        for (who, lacks) in lacking {
            let letters = Some((None, lacks.letters)).filter(|(_, letters)| !letters.is_empty());
            let events = lacks.events.into_iter().map(|(server, events)| (Some(server), events));
            for what in letters.into_iter().chain(events) {
                same.entry(what).or_default().push(who);
            }
        }
        let mut all = Vec::new();
        for ((server, items), people) in same {
            for (items, events) in self.in_parts(server, items) {
                let load = match server {
                    None => Load::Letters(events),
                    Some(server) => Load::Events { server, events },
                };
                let to = people.chunks(MAX_PEOPLE);
                all.extend(to.map(|to| Leaving { to: to.to_vec(), load: load.clone(), server, items: items.clone() }));
            }
        }
        all
    }

    fn in_parts(&self, server: Option<ServerId>, items: Vec<EventId>) -> Vec<(Vec<EventId>, Vec<SignedEvent>)> {
        let mut parts = vec![(Vec::new(), Vec::new())];
        let mut size = 0;
        for id in items {
            let event = match &server {
                None => self.talks.of_event(&id).and_then(|talk| talk.events.event(&id)),
                Some(server) => self.servers.get(server).and_then(|data| data.events.event(&id)),
            };
            let Some(event) = event else { continue };
            let bytes = event.bytes.len() + event.sig.len() + 8;
            if size + bytes > MAX_LOAD && size > 0 {
                parts.push((Vec::new(), Vec::new()));
                size = 0;
            }
            size += bytes;
            if let Some((items, events)) = parts.last_mut() {
                items.push(id);
                events.push(event.clone());
            }
        }
        parts.retain(|(items, _)| !items.is_empty());
        parts
    }

    /// Notes that something is in the mailbox now.
    pub fn was_left(&mut self, id: ParcelId, what: Leaving, now: u64) -> Result<()> {
        let Leaving { to, server, items, .. } = what;
        let waiting = to.into_iter().collect();
        let left = Left { at: now, server, items, waiting, collected: BTreeSet::new() };
        self.store.set_left(&id, &left)?;
        self.mail.add(id, left);
        Ok(())
    }

    /// The parcels of ours that wait for someone, as far as we know.
    pub fn waiting_parcels(&self) -> Vec<ParcelId> {
        self.mail.left.iter().filter(|(_, left)| !left.waiting.is_empty()).map(|(id, _)| *id).collect()
    }

    /// Only these have yet to collect a parcel. Returns whether that is news.
    pub fn still_waits_for(&mut self, id: &ParcelId, people: &[Key]) -> Result<bool> {
        let Some(left) = self.mail.left.get_mut(id) else { return Ok(false) };
        let collected: Vec<Key> = left.waiting.iter().filter(|who| !people.contains(who)).copied().collect();
        for who in &collected {
            left.waiting.remove(who);
            left.collected.insert(*who);
        }
        if !collected.is_empty() {
            self.store.set_left(id, left)?;
        }
        Ok(!collected.is_empty())
    }

    /// Takes in what `from` left for us, with the same checks as if they were here.
    pub fn take_load(&mut self, from: Key, load: CheckedLoad) -> Result<Taken> {
        match load {
            CheckedLoad::File => Ok(Taken::Unwanted),
            CheckedLoad::Letters(letters) => {
                if !self.contacts().contains(&from) {
                    return Ok(Taken::Unknown);
                }
                let (_, new) = self.take_letters(from, letters)?;
                Ok(if new { Taken::Letters } else { Taken::Known })
            }
            CheckedLoad::Events { server, mut events } => {
                if !self.my_servers().contains(&server) {
                    return Ok(Taken::Unwanted);
                }
                events.retain(|event| event.body.author == from);
                if !self.may_leave_events(&server, &from, &events) {
                    return Ok(Taken::Unknown);
                }
                let result = self.ingest(server, events, false)?;
                Ok(if result.new.is_empty() { Taken::Known } else { Taken::Events(server, result) })
            }
        }
    }

    /// Whether someone is on a server of ours, was until they left, or shows how they joined.
    fn may_leave_events(&self, server: &ServerId, who: &Key, events: &[Checked]) -> bool {
        let Some(data) = self.servers.get(server) else { return false };
        let state = &data.state;
        if state.members.contains_key(who) {
            return true;
        }
        if state.banned.contains(who) {
            return false;
        }
        let left = data.joins.contains_key(who) && !state.removed.contains_key(who);
        left || events.iter().any(|event| match &event.body.action {
            Action::Join { invite, .. } => {
                invite.server == *server
                    && invite.verify().is_ok()
                    && invite.expires_ms > event.body.ts
                    && state.members.contains_key(&invite.issuer)
                    && state.still_good_for(invite, who)
            }
            _ => false,
        })
    }

    /// Makes sure that what was taken in outlasts a power cut, before the mailbox lets go of it.
    pub fn settle_mail(&self) -> Result<()> {
        // What is stored in no hurry is on the disk once something after it is.
        self.store.set_meta("mail/collected", &now_ms().to_le_bytes())
    }
}

impl Talk {
    /// Who last let someone into this conversation, and when.
    pub(super) fn brought_in(&self, who: &Key) -> Option<(Key, crate::history::Place)> {
        let mut found = None;
        let mut there = false;
        for (id, body) in self.events.bodies() {
            if let crate::talk::Content::Keys { people, .. } = &body.content {
                let now = people.contains(who);
                if now && !there {
                    found = Some((body.author, (body.ts, *id)));
                }
                there = now;
            }
        }
        found
    }
}
