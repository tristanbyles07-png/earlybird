//! Signed events in the order in which they count: by time, and by id where that is the same.

use std::collections::{BTreeMap, HashMap};
use std::ops::Bound::{Excluded, Unbounded};

use crate::{EventId, SignedEvent};

/// Where an event belongs among the others.
pub(crate) type Place = (u64, EventId);

pub(crate) struct History<B> {
    events: BTreeMap<Place, (B, SignedEvent)>,
    times: HashMap<EventId, u64>,
}

impl<B> Default for History<B> {
    fn default() -> Self {
        Self { events: BTreeMap::new(), times: HashMap::new() }
    }
}

impl<B> History<B> {
    pub fn add(&mut self, place: Place, body: B, event: SignedEvent) {
        self.times.insert(place.1, place.0);
        self.events.insert(place, (body, event));
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn contains(&self, id: &EventId) -> bool {
        self.times.contains_key(id)
    }

    pub fn place(&self, id: &EventId) -> Option<Place> {
        self.times.get(id).map(|ts| (*ts, *id))
    }

    pub fn body(&self, id: &EventId) -> Option<&B> {
        self.events.get(&self.place(id)?).map(|(body, _)| body)
    }

    pub fn event(&self, id: &EventId) -> Option<&SignedEvent> {
        self.events.get(&self.place(id)?).map(|(_, event)| event)
    }

    pub fn bodies(&self) -> impl Iterator<Item = (&EventId, &B)> + Clone {
        self.events.iter().map(|((_, id), (body, _))| (id, body))
    }

    pub fn iter_ids(&self) -> impl DoubleEndedIterator<Item = (Place, &B)> {
        self.events.iter().map(|(place, (body, _))| (*place, body))
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&B, &SignedEvent)> {
        self.events.values().map(|(body, event)| (body, event))
    }

    /// Whether `holds` is true of everything after `place`, which is not to be a lot.
    pub fn after(&self, place: Place, mut holds: impl FnMut(&EventId, &B) -> bool) -> bool {
        const LOT: usize = 1000;
        let mut later = self.events.range((Excluded(place), Unbounded));
        later.by_ref().take(LOT).all(|((_, id), (body, _))| holds(id, body)) && later.next().is_none()
    }
}
