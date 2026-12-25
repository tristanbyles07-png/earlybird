//! What we share from this computer. Each share belongs to one message: whoever can read that may have it, for as long as
//! the message stands.

use std::path::PathBuf;

use anyhow::{Result, ensure};

use super::Node;
use crate::share::Gathered;
use crate::{EventId, Key, ServerId, ShareId, Shared, SignedEvent, files_shared_in};

/// Where the downloads we have started are stored.
const DOWNLOADS: &str = "downloads";

pub(crate) struct KeptShare {
    pub place: ServerId,
    pub message: EventId,
    pub root: PathBuf,
}

impl Node {
    /// Posts a card for what was gathered. From then on the others there can fetch it.
    pub fn share_files(&mut self, place: ServerId, channel: EventId, what: &Gathered) -> Result<SignedEvent> {
        let event = self.post(place, channel, &what.shared.to_string(), None)?;
        let kept = KeptShare { place, message: event.id(), root: what.root.clone() };
        self.store.add_share(&what.shared.id, &kept, &what.contents)?;
        Ok(event)
    }

    /// Where something we share is, unless it is no longer shared.
    pub fn my_share(&self, id: &ShareId) -> Option<PathBuf> {
        let kept = self.store.share(id).ok().flatten()?;
        self.stands(&kept, id).then_some(kept.root)
    }

    /// Everything we share.
    pub fn my_shares(&self) -> Vec<Shared> {
        let kept = self.store.shares().unwrap_or_default();
        let card = |(id, kept): &(ShareId, KeptShare)| {
            let message = self.server(&kept.place)?.message(&kept.message)?;
            files_shared_in(&message.text).find(|shared| shared.id == *id)
        };
        kept.iter().filter_map(card).collect()
    }

    /// Stops sharing it. The message stays, and says so to whoever tries.
    pub fn stop_sharing_files(&mut self, id: &ShareId) -> Result<()> {
        self.store.remove_share(id)
    }

    /// Whether the message it belongs to is still there and still has it.
    pub(super) fn stands(&self, kept: &KeptShare, id: &ShareId) -> bool {
        self.server(&kept.place).is_some_and(|state| {
            let message = state.message(&kept.message).filter(|message| message.author == self.me());
            state.members.contains_key(&self.me())
                && message.is_some_and(|message| files_shared_in(&message.text).any(|shared| shared.id == *id))
        })
    }

    /// Where it is, if `who` may have it.
    pub fn share_for(&self, who: &Key, id: &ShareId) -> Option<PathBuf> {
        let kept = self.store.share(id).ok().flatten()?;
        let theirs = self.server(&kept.place).is_some_and(|state| state.members.contains_key(who));
        (theirs && self.stands(&kept, id)).then_some(kept.root)
    }

    pub fn share_contents(&self, id: &ShareId) -> Result<Vec<u8>> {
        let contents = self.store.share_contents(id)?;
        ensure!(blake3::hash(&contents).as_bytes() == id, "the list of files is damaged");
        Ok(contents)
    }

    /// Forgets shares whose message is gone.
    pub(super) fn tidy_shares(&mut self) -> Result<()> {
        for (id, kept) in self.store.shares()? {
            if !self.stands(&kept, &id) {
                self.store.remove_share(&id)?;
            }
        }
        Ok(())
    }

    /// The downloads under way, as whoever runs them stored them.
    pub fn downloads(&self) -> Option<Vec<u8>> {
        self.store.meta(DOWNLOADS).ok().flatten()
    }

    pub fn set_downloads(&self, stored: &[u8]) -> Result<()> {
        self.store.set_meta(DOWNLOADS, stored)
    }
}
