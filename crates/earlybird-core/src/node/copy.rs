//! Our copy of one server: its events, and what they come to.

use std::collections::{BTreeMap, BTreeSet};

use super::limits::weight;
use crate::history::{History, Place};
use crate::state::{either_way, replay};
use crate::{Action, Body, EventId, Key, ServerId, ServerState, SignedEvent};

/// Which of someone's events are here, by number.
#[derive(Default)]
pub(super) struct Numbers {
    /// All up to this one are.
    pub top: u64,
    /// And these, with others missing before them.
    beyond: BTreeSet<u64>,
    /// What all of theirs takes, for the limits.
    pub size: u64,
}

impl Numbers {
    pub fn add(&mut self, number: u64) {
        if number > self.top {
            self.beyond.insert(number);
        }
        while self.beyond.remove(&(self.top + 1)) {
            self.top += 1;
        }
    }

    pub fn highest(&self) -> u64 {
        self.beyond.last().copied().unwrap_or(self.top)
    }
}

#[derive(Default)]
pub(super) struct ServerData {
    /// Added to with `add` only.
    pub events: History<Body>,
    pub numbers: BTreeMap<Key, Numbers>,
    /// How each member last joined.
    pub joins: BTreeMap<Key, Place>,
    pub state: ServerState,
    /// The last event the state has seen.
    pub latest: Place,
    /// We joined with an invite and its history is still coming in. It may hold things we said ourselves, with an
    /// identity since restored from a backup, so we say nothing new until we know how far our own numbering got.
    pub arriving: bool,
}

impl ServerData {
    pub fn add(&mut self, id: EventId, body: Body, event: SignedEvent) {
        let place = (body.ts, id);
        let numbers = self.numbers.entry(body.author).or_default();
        numbers.add(body.seq);
        numbers.size += weight(&event);
        if matches!(body.action, Action::Join { .. }) {
            let last = self.joins.entry(body.author).or_insert(place);
            *last = place.max(*last);
        }
        self.events.add(place, body, event);
    }

    /// The number of the last event we have of someone's.
    pub fn last_number(&self, author: &Key) -> u64 {
        self.numbers.get(author).map_or(0, Numbers::highest)
    }

    /// Whether the state can take in a new event as it is, and be the same as after a replay.
    pub fn fits_in(&self, place: Place) -> bool {
        let Some(body) = self.events.body(&place.1) else { return false };
        if place > self.latest {
            // A removal reaches backwards.
            return body.action.removal().is_none();
        }
        // How fast someone may post depends on the messages around it.
        let counts = matches!(body.action, Action::Post { .. } | Action::PostTo { .. } | Action::Delete { .. });
        !(counts && self.state.automod.no_flooding)
            && self.events.after(place, |id, other| either_way((&place.1, body), (id, other)))
    }

    pub fn rebuild(&mut self, server: ServerId) {
        self.latest = self.events.bodies().last().map_or_else(Default::default, |(id, body)| (body.ts, *id));
        self.state = replay(server, self.events.bodies());
    }

    /// Brings the state up to date after `new` events were stored.
    pub fn update(&mut self, server: ServerId, new: &[EventId]) {
        let mut added: Vec<Place> = new.iter().filter_map(|id| self.events.place(id)).collect();
        added.sort();
        if !added.iter().all(|place| self.fits_in(*place)) {
            return self.rebuild(server);
        }
        for place in added {
            if let Some(body) = self.events.body(&place.1)
                && self.state.check(&place.1, body).is_ok()
            {
                self.state.apply(place.1, body);
            }
            self.latest = self.latest.max(place);
        }
    }
}
