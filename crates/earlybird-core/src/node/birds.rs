//! The bird we go by, and those of our friends. On a server it is part of the history, as our pictures are. Friends with
//! whom we share no server are told when we meet.

use std::collections::BTreeMap;

use anyhow::Result;

use super::{Node, Standing};
use crate::store::Store;
use crate::{Action, Bird, Key, ServerId, SignedEvent};

/// Where our own choice is stored, and what friends said of theirs.
const MINE: &str = "bird";
const FRIENDS: &str = "friends/birds";

pub(super) fn read(store: &Store) -> BTreeMap<Key, Bird> {
    let stored = store.meta(FRIENDS).ok().flatten();
    stored.and_then(|bytes| postcard::from_bytes(&bytes).ok()).unwrap_or_default()
}

impl Node {
    /// The bird we go by. None, if we have never chosen one.
    pub fn my_bird(&self) -> Option<Bird> {
        let stored = self.store.meta_kept(MINE).ok().flatten();
        stored.and_then(|bytes| postcard::from_bytes(&bytes).ok())
    }

    pub(super) fn keep_my_bird(&mut self, bird: Bird) -> Result<()> {
        self.store.set_meta(MINE, &postcard::to_stdvec(&bird)?)
    }

    /// Returns the events that tell each server about our new bird.
    pub fn set_my_bird(&mut self, bird: Bird) -> Result<Vec<(ServerId, SignedEvent)>> {
        self.keep_my_bird(bird)?;
        let mut events = Vec::new();
        for server in self.my_servers() {
            events.extend(self.settle_bird(server)?.map(|event| (server, event)));
        }
        self.dress_talks();
        Ok(events)
    }

    /// Makes a server agree with us about our bird. Returns the event, if it took one.
    pub(super) fn settle_bird(&mut self, server: ServerId) -> Result<Option<SignedEvent>> {
        let (me, mine) = (self.me(), self.my_bird());
        let Some(mine) = mine.filter(|_| self.server(&server).is_some_and(|s| s.bird_of(&me) != mine)) else {
            return Ok(None);
        };
        self.append(server, Action::SetBird(mine)).map(Some)
    }

    /// What a friend told us, or someone who asks to be one.
    pub fn bird_of_friend(&self, key: &Key) -> Option<Bird> {
        self.friends_birds.get(key).copied()
    }

    /// Our bird, for whoever is told how we look: friends, and those we asked.
    pub fn bird_for(&self, key: &Key) -> Option<Bird> {
        let told = |standing: &Standing| matches!(standing, Standing::Friends { .. } | Standing::Asked { .. });
        self.friend(key).filter(|friend| told(&friend.standing)).and_then(|_| self.my_bird())
    }

    /// Takes what someone says of their bird. Returns whether that was new.
    pub fn take_bird(&mut self, from: Key, bird: Bird) -> Result<bool> {
        let knows = |standing: &Standing| matches!(standing, Standing::Friends { .. } | Standing::Asking);
        let welcome = self.friend(&from).is_some_and(|friend| knows(&friend.standing));
        if !welcome || self.bird_of_friend(&from) == Some(bird) {
            return Ok(false);
        }
        self.friends_birds.insert(from, bird);
        // Those who are no longer friends are forgotten along the way.
        let friends = &self.friends;
        self.friends_birds.retain(|key, _| friends.contains_key(key));
        self.store.set_meta(FRIENDS, &postcard::to_stdvec(&self.friends_birds)?)?;
        self.dress_talks();
        Ok(true)
    }
}
