//! The pictures people go by, and the emoji, stickers and sounds of servers.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};

use super::{Friend, Node, Standing};
use crate::{
    Action, AssetKind, Custom, EventId, Key, MAX_PICTURE_BYTES, PictureId, Pictures, ServerId, ServerState,
    SignedEvent, picture_id,
};

/// Where our own choice of pictures is stored.
pub(super) const PICTURES: &str = "pictures";
/// Where the emoji and stickers we have equipped are stored.
const EQUIPPED: &str = "equipped";

impl Node {
    /// The pictures we go by.
    pub fn my_pictures(&self) -> Pictures {
        let stored = self.store.meta_kept(PICTURES).ok().flatten();
        stored.and_then(|bytes| postcard::from_bytes(&bytes).ok()).unwrap_or_default()
    }

    /// Keeps a picture file, to go by or because a member goes by it. Returns its id.
    pub fn add_picture(&mut self, data: &[u8]) -> Result<PictureId> {
        ensure!(!data.is_empty() && data.len() <= MAX_PICTURE_BYTES, "that picture is too large");
        let id = picture_id(data);
        self.store.add_picture(&id, data)?;
        self.held.insert(id, data.len() as u64);
        Ok(id)
    }

    /// Returns the events that tell each server about our new pictures.
    pub fn set_my_pictures(&mut self, pictures: Pictures) -> Result<Vec<(ServerId, SignedEvent)>> {
        ensure!(pictures.ids().all(|id| self.held.contains_key(&id)), "that picture is missing");
        self.store.set_meta(PICTURES, &postcard::to_stdvec(&pictures)?)?;
        let mut events = Vec::new();
        for server in self.my_servers() {
            events.extend(self.settle_pictures(server)?.map(|event| (server, event)));
        }
        self.dress_talks();
        Ok(events)
    }

    /// Makes a server agree with us about our pictures and our bird. Returns the events it took.
    pub(super) fn settle_looks(&mut self, server: ServerId) -> Result<Vec<SignedEvent>> {
        Ok(self.settle_pictures(server)?.into_iter().chain(self.settle_bird(server)?).collect())
    }

    /// The same for our pictures alone.
    fn settle_pictures(&mut self, server: ServerId) -> Result<Option<SignedEvent>> {
        let me = self.me();
        let mine = self.my_pictures();
        if self.server(&server).is_none_or(|s| s.pictures_of(&me) == mine) {
            return Ok(None);
        }
        self.append(server, Action::SetPictures(mine)).map(Some)
    }

    /// Adds an emoji, a sticker or a sound to a server, for everyone on it.
    pub fn add_asset(&mut self, server: ServerId, kind: AssetKind, name: &str, data: &[u8]) -> Result<SignedEvent> {
        let action = Action::AddAsset { kind, name: name.trim().to_owned(), file: picture_id(data) };
        // Asked first, so that a refusal leaves no file behind.
        self.draft(server, action.clone())?;
        self.add_picture(data)?;
        self.append(server, action)
    }

    pub fn remove_asset(&mut self, server: ServerId, asset: EventId) -> Result<SignedEvent> {
        self.append(server, Action::RemoveAsset { asset })
    }

    /// The emoji and stickers we keep to use anywhere, whatever becomes of the server they are from.
    pub fn equipped(&self) -> Vec<Custom> {
        let stored = self.store.meta_kept(EQUIPPED).ok().flatten();
        stored.and_then(|bytes| postcard::from_bytes(&bytes).ok()).unwrap_or_default()
    }

    /// Equips something, or puts it away if it already is.
    pub fn toggle_equipped(&mut self, custom: &Custom) -> Result<()> {
        let mut equipped = self.equipped();
        let before = equipped.len();
        equipped.retain(|one| (one.kind, one.file) != (custom.kind, custom.file));
        if equipped.len() == before {
            ensure!(self.held.contains_key(&custom.file), "it has not arrived yet, try again in a moment");
            equipped.push(custom.clone());
        }
        self.store.set_meta(EQUIPPED, &postcard::to_stdvec(&equipped)?)
    }

    pub fn picture(&self, id: &PictureId) -> Option<Vec<u8>> {
        // The screen asks at every draw while one is on its way, so "no" has to be quick.
        if !self.held.contains_key(id) {
            return None;
        }
        self.store.picture(id).ok().flatten()
    }

    /// Pictures people on our servers go by that are not here yet, each with who may have it: whose it is first.
    pub fn missing_pictures(&self) -> Vec<(PictureId, Vec<Key>)> {
        let me = self.me();
        let mut missing: BTreeMap<PictureId, Vec<Key>> = BTreeMap::new();
        if self.is_full() {
            return Vec::new();
        }
        for state in self.places() {
            let here: BTreeSet<PictureId> = state.files().filter(|id| self.held.contains_key(id)).collect();
            if here.iter().filter_map(|id| self.held.get(id)).sum::<u64>() >= self.gate.limits.pictures {
                continue;
            }
            for id in state.files().filter(|id| !self.held.contains_key(id)) {
                let whose =
                    state.pictures.iter().filter(|(_, p)| p.ids().any(|theirs| theirs == id)).map(|(key, _)| key);
                let holders = missing.entry(id).or_default();
                for key in whose.chain(state.members.keys()) {
                    if *key != me && !holders.contains(key) {
                        holders.push(*key);
                    }
                }
            }
        }
        for friend in self.friends() {
            for id in Self::pictures_wanted(friend).filter(|id| !self.held.contains_key(id)) {
                let holders = missing.entry(id).or_default();
                holders.retain(|key| *key != friend.key);
                holders.insert(0, friend.key);
            }
        }
        missing.into_iter().collect()
    }

    /// The pictures to have of a friend, or of someone who asks to be one: only their photo then.
    fn pictures_wanted(friend: &Friend) -> impl Iterator<Item = PictureId> + use<> {
        let Pictures { photo, banner } = friend.look.pictures;
        let asks = friend.standing == Standing::Asking;
        photo.filter(|_| asks || friend.is_friend()).into_iter().chain(banner.filter(|_| friend.is_friend()))
    }

    /// May this peer be sent this picture? Only if a server or conversation we both belong to shows it, or if it is ours
    /// and they are a friend or were asked to be.
    pub fn may_have_picture(&self, peer: &Key, id: &PictureId) -> bool {
        let friend = self.friend(peer).is_some_and(|f| f.is_friend() || matches!(f.standing, Standing::Asked { .. }));
        if friend && self.my_pictures().ids().any(|mine| mine == *id) {
            return true;
        }
        self.places().any(|state| state.members.contains_key(peer) && state.files().any(|used| used == *id))
    }

    /// Drops pictures nothing shows any more.
    pub(super) fn forget_old_pictures(&mut self) -> Result<()> {
        let mut used: BTreeSet<PictureId> = self.my_pictures().ids().collect();
        used.extend(self.servers.values().flat_map(|d| d.state.files()));
        used.extend(self.places().flat_map(ServerState::files));
        used.extend(self.equipped().iter().map(|custom| custom.file));
        used.extend(self.friends().flat_map(Self::pictures_wanted));
        let old: Vec<PictureId> = self.held.keys().filter(|id| !used.contains(*id)).copied().collect();
        for id in old {
            self.store.remove_picture(&id)?;
            self.held.remove(&id);
        }
        Ok(())
    }
}
