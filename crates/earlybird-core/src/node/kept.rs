//! Files that friends get by themselves: which of the shared ones those are, who has ours already, and which of ours wait
//! in the mailbox for whom.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::Node;
use super::mail::KEEP_MS;
use crate::parcel::{FileLoad, ParcelKey};
use crate::{EventId, Key, ServerId, ServerState, ShareId, Shared, files_shared_in};

/// How long after it was shared something is fetched without a click, and left for people who are away.
const RECENT_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// What is larger goes straight from one computer to the other, and only when asked for.
const MAX_BYTES: u64 = 100 * 1024 * 1024;
const MAX_FILES: u64 = 1000;
/// Set if files are only fetched when asked for.
const ASK: &str = "files/ask";
/// Where the files that came by themselves are listed.
const KEPT: &str = "files/kept";

impl Shared {
    /// Whether friends get it by themselves, and by way of the mailbox.
    pub fn goes_by_itself(&self) -> bool {
        self.bytes <= MAX_BYTES && self.files <= MAX_FILES
    }
}

/// Something that someone else shared lately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub place: ServerId,
    pub message: EventId,
    pub from: Key,
    pub what: Shared,
    /// Whether to fetch it without being asked: we were there already when it was shared.
    pub by_itself: bool,
}

/// A share of ours in the mailbox, or on its way there.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileParcel {
    pub key: ParcelKey,
    pub load: FileLoad,
    pub at: u64,
    /// All of it is there.
    pub whole: bool,
    pub waiting: BTreeSet<Key>,
}

/// What we know of who has a share of ours.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Handed {
    has: BTreeSet<Key>,
    parcel: Option<FileParcel>,
}

impl Node {
    /// Whether files that friends share are fetched without being asked for.
    pub fn fetches_files(&self) -> bool {
        self.store.meta_kept(ASK).ok().flatten().is_none()
    }

    pub fn set_fetches_files(&self, on: bool) -> Result<()> {
        if on { self.store.remove_meta(ASK) } else { self.store.set_meta(ASK, &[]) }
    }

    /// The files that came by themselves, as whoever fetches them stored them.
    pub fn kept_files(&self) -> Option<Vec<u8>> {
        self.store.meta(KEPT).ok().flatten()
    }

    pub fn set_kept_files(&self, stored: &[u8]) -> Result<()> {
        self.store.set_meta(KEPT, stored)
    }

    /// When someone last came to a place: later things are theirs to have.
    fn came(&self, place: &ServerId, who: &Key) -> u64 {
        if let Some(talk) = self.talk(place) {
            return talk.brought_in(who).map_or(0, |(_, (at, _))| at);
        }
        self.servers.get(place).and_then(|data| data.joins.get(who)).map_or(0, |(at, _)| *at)
    }

    /// What others shared lately.
    pub fn recent_cards(&self, now: u64) -> Vec<Card> {
        let (me, old) = (self.me(), now.saturating_sub(RECENT_MS));
        let mut cards = Vec::new();
        for state in self.places().filter(|state| state.members.contains_key(&me)) {
            let since = self.mail.since.max(self.came(&state.id, &me));
            for message in state.recent_messages(old).filter(|message| message.author != me) {
                cards.extend(files_shared_in(&message.text).map(|what| Card {
                    place: state.id,
                    message: message.id,
                    from: message.author,
                    by_itself: message.ts >= since && what.goes_by_itself(),
                    what,
                }));
            }
        }
        cards
    }

    /// Whether a message is still there and still has this in it.
    pub fn card_stands(&self, place: &ServerId, message: &EventId, id: &ShareId) -> bool {
        let message = self.server(place).and_then(|state| state.message(message));
        message.is_some_and(|message| files_shared_in(&message.text).any(|shared| shared.id == *id))
    }

    /// Who should have something we share and may not, apart from those for whom all of it is in the mailbox.
    pub fn lacks_file(&self, id: &ShareId, now: u64) -> BTreeSet<Key> {
        self.wants_file(id, now).unwrap_or_default()
    }

    fn wants_file(&self, id: &ShareId, now: u64) -> Option<BTreeSet<Key>> {
        let kept = self.store.share(id).ok().flatten().filter(|kept| self.stands(kept, id))?;
        let state: &ServerState = self.server(&kept.place)?;
        let message = state.message(&kept.message)?;
        let what = files_shared_in(&message.text).find(|shared| shared.id == *id)?;
        if !what.goes_by_itself() || message.ts < self.mail.since.max(now.saturating_sub(RECENT_MS)) {
            return None;
        }
        let handed = self.mail.files.get(id);
        let waits = |who: &Key| {
            let parcel = handed.and_then(|handed| handed.parcel.as_ref());
            parcel.is_some_and(|parcel| parcel.whole && parcel.waiting.contains(who))
        };
        let lacks = |who: &&Key| {
            **who != self.me()
                && !handed.is_some_and(|handed| handed.has.contains(*who))
                && !waits(who)
                && self.came(&kept.place, who) <= message.ts
        };
        Some(state.members.keys().filter(lacks).copied().collect())
    }

    /// Everything we share that someone may lack.
    pub fn lacking_files(&self, now: u64) -> BTreeMap<ShareId, BTreeSet<Key>> {
        if !self.leaves_mail() {
            return BTreeMap::new();
        }
        let shares = self.store.shares().unwrap_or_default();
        let lacking = shares.iter().filter_map(|(id, _)| Some((*id, self.wants_file(id, now)?)));
        lacking.filter(|(_, who)| !who.is_empty()).collect()
    }

    /// For whom something we share waits in the mailbox, all of it.
    pub fn file_waits_for(&self, id: &ShareId) -> Vec<Key> {
        let parcel = self.file_parcel(id).filter(|parcel| parcel.whole);
        parcel.map_or_else(Vec::new, |parcel| parcel.waiting.iter().copied().collect())
    }

    pub fn file_parcel(&self, id: &ShareId) -> Option<&FileParcel> {
        self.mail.files.get(id)?.parcel.as_ref()
    }

    pub fn file_parcels(&self) -> Vec<(ShareId, FileParcel)> {
        let all = self.mail.files.iter();
        all.filter_map(|(id, handed)| Some((*id, handed.parcel.clone()?))).collect()
    }

    /// Notes that this is in the mailbox, or on its way there, or no longer.
    pub fn set_file_parcel(&mut self, id: &ShareId, parcel: Option<FileParcel>) -> Result<()> {
        self.change_handed(id, |handed| handed.parcel = parcel)
    }

    /// Someone has all of something we share.
    pub fn has_file(&mut self, id: &ShareId, who: Key) -> Result<()> {
        let theirs = self.mail.files.get(id).is_some_and(|handed| handed.has.contains(&who));
        if theirs || self.wants_file(id, crate::now_ms()).is_none() {
            return Ok(());
        }
        self.change_handed(id, |handed| {
            handed.has.insert(who);
        })
    }

    /// Only these have yet to collect a share of ours that is in the mailbox.
    pub fn file_still_waits_for(&mut self, id: &ShareId, people: &[Key]) -> Result<()> {
        let Some(parcel) = self.file_parcel(id).filter(|parcel| parcel.whole) else { return Ok(()) };
        if parcel.waiting.iter().all(|who| people.contains(who)) {
            return Ok(());
        }
        self.change_handed(id, |handed| {
            let Some(parcel) = &mut handed.parcel else { return };
            handed.has.extend(parcel.waiting.extract_if(.., |who| !people.contains(who)));
            if parcel.waiting.is_empty() {
                handed.parcel = None;
            }
        })
    }

    fn change_handed(&mut self, id: &ShareId, change: impl FnOnce(&mut Handed)) -> Result<()> {
        let handed = self.mail.files.entry(*id).or_default();
        change(handed);
        self.store.set_handed(id, handed)
    }

    /// Parcels with files to take out of the mailbox: no longer shared, or nobody needs them there.
    pub fn files_to_take_back(&self) -> Vec<(ShareId, FileParcel)> {
        let needless = |id: &ShareId, handed: &Handed| {
            let everyone = |parcel: &FileParcel| parcel.waiting.iter().all(|who| handed.has.contains(who));
            handed.parcel.as_ref().is_some_and(everyone) || self.my_share(id).is_none()
        };
        let all = self.mail.files.iter().filter(|(id, handed)| needless(id, handed));
        all.filter_map(|(id, handed)| Some((*id, handed.parcel.clone()?))).collect()
    }

    /// Forgets what is said of shares that are no more, and parcels that have lapsed.
    pub fn tidy_file_mail(&mut self, now: u64) -> Result<()> {
        let gone =
            |(id, handed): (&ShareId, &Handed)| (handed.parcel.is_none() && self.my_share(id).is_none()).then_some(*id);
        let gone: Vec<ShareId> = self.mail.files.iter().filter_map(gone).collect();
        for id in gone {
            self.mail.files.remove(&id);
            self.store.remove_handed(&id)?;
        }
        let lapsed = |(id, parcel): (ShareId, FileParcel)| (parcel.at.saturating_add(KEEP_MS) <= now).then_some(id);
        for id in self.file_parcels().into_iter().filter_map(lapsed) {
            self.set_file_parcel(&id, None)?;
        }
        Ok(())
    }
}
