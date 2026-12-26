//! Passing events between copies.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};

use super::joining::agreed_key;
use super::pictures::PICTURES;
use super::{Node, arriving_key};
use crate::{Action, Body, Checked, EventId, Invite, Key, Pictures, ServerId, SignedEvent, now_ms};

/// Events dated further ahead than this are refused as a broken clock.
pub(super) const MAX_CLOCK_SKEW_MS: u64 = 24 * 60 * 60 * 1000;

/// For each author, the highest event number such that all earlier ones are here.
pub type VersionVector = BTreeMap<Key, u64>;

/// What a batch from a peer changed.
#[derive(Debug, Default)]
pub struct Ingested {
    /// Events that were new to this copy.
    pub new: Vec<SignedEvent>,
    /// What we had to say for ourselves, for the others: our join when this batch let us make one, and our pictures.
    pub ours: Vec<SignedEvent>,
    /// Whether we belong to the server now and did not before.
    pub joined: bool,
    /// Who sent more than we take in for now: see `limits`.
    pub over: BTreeSet<Key>,
}

impl Node {
    /// Takes events from a peer. Anything new should be passed on to others. `caught_up` says that whoever invited us
    /// has now sent all they have, which is when a waiting invite is used.
    pub fn ingest(&mut self, server: ServerId, events: Vec<Checked>, caught_up: bool) -> Result<Ingested> {
        self.take_in(server, events, caught_up, true)
    }

    /// The same. What the person themself opened has no limits.
    pub(super) fn take_in(
        &mut self,
        server: ServerId,
        events: Vec<Checked>,
        caught_up: bool,
        limited: bool,
    ) -> Result<Ingested> {
        ensure!(self.servers.contains_key(&server), "we are not in that server");
        let was_ours = self.my_servers().contains(&server);
        let latest_allowed = now_ms() + MAX_CLOCK_SKEW_MS;
        let mut ours = Vec::new();
        let mut seen = BTreeSet::new();
        let known = &self.servers[&server].events;
        let mut fresh = events;
        fresh.retain(|Checked { id, body, .. }| {
            let belongs = body.server.map_or(*id == server, |s| s == server);
            belongs && body.ts <= latest_allowed && !known.contains(id) && seen.insert(*id)
        });
        // Without room for the history, this is no time to join.
        let caught_up = caught_up && (fresh.is_empty() || !limited || !self.is_full());
        let over = if limited { self.limit(&server, &mut fresh) } else { BTreeSet::new() };
        let new: Vec<SignedEvent> = fresh.iter().map(|e| e.event.clone()).collect();
        if !fresh.is_empty()
            && let Some(data) = self.servers.get_mut(&server)
        {
            self.store.add_events(&server, fresh.iter().map(|e| (&e.id, &e.event)))?;
            let ids: Vec<EventId> = fresh.iter().map(|e| e.id).collect();
            for Checked { id, body, event } in fresh {
                data.add(id, body, event);
            }
            data.update(server, &ids);
            self.clear_out(server)?;
            self.dress_talks();
            self.catch_up(&server)?;
        }
        if caught_up
            && let Some(invite) = self.pending.get(&server).cloned()
            && self.servers[&server].state.is_founded()
        {
            self.store.remove_meta(&arriving_key(&server))?;
            if let Some(data) = self.servers.get_mut(&server) {
                data.arriving = false;
            }
            let me = self.me();
            let state = &self.servers[&server].state;
            let member = state.members.contains_key(&me);
            let over = state.deleted.is_some() || invite.expires_ms < now_ms();
            let dead = over || state.banned.contains(&me) || !state.still_good_for(&invite, &me);
            // Nobody joins without having been shown the rules.
            let unread = !state.rules.is_empty() && self.store.meta(&agreed_key(&server))?.is_none();
            if member || dead {
                self.clear_pending(server)?;
            } else if unread || self.looking.contains(&server) {
                self.look(server)?;
            } else if let Some(display_name) = self.display_name()
                && let Ok(event) = self.append(server, Action::Join { invite, display_name })
            {
                ours.push(event);
                self.clear_pending(server)?;
            }
            if self.my_servers().contains(&server) {
                // Someone back from a backup finds their pictures here.
                let theirs = self.servers[&server].state.pictures_of(&me);
                if self.my_pictures() == Pictures::default() && theirs != Pictures::default() {
                    self.store.set_meta(PICTURES, &postcard::to_stdvec(&theirs)?)?;
                }
                if let Some(theirs) = self.servers[&server].state.bird_of(&me).filter(|_| self.my_bird().is_none()) {
                    self.keep_my_bird(theirs)?;
                }
                ours.extend(self.settle_looks(server)?);
            }
        }
        let joined = !was_ours && self.my_servers().contains(&server);
        Ok(Ingested { new, ours, joined, over })
    }

    /// For someone who has been removed: the history up to their removal, so
    /// they learn of it and nothing said afterwards.
    pub fn removal_history(&self, server: &ServerId, peer: &Key, theirs: &VersionVector) -> Option<Vec<SignedEvent>> {
        let data = self.servers.get(server)?;
        if data.state.members.contains_key(peer) || !data.state.removed.contains_key(peer) {
            return None;
        }
        let removes = |body: &Body| body.action.removal().is_some_and(|removal| removal.member == *peer);
        let all: Vec<_> = data.events.iter().collect();
        let end = all.iter().rposition(|(body, _)| removes(body))?;
        Some(all[..=end].iter().filter(|(body, _)| lacks(theirs, body)).map(|(_, event)| (*event).clone()).collect())
    }

    pub fn vector(&self, server: &ServerId) -> VersionVector {
        let numbers = self.servers.get(server).into_iter().flat_map(|d| &d.numbers);
        numbers.map(|(author, numbers)| (*author, numbers.top)).collect()
    }

    /// Events a peer with `theirs` does not have yet, oldest first.
    pub fn missing_for(&self, server: &ServerId, theirs: &VersionVector) -> Vec<SignedEvent> {
        let Some(data) = self.servers.get(server) else { return Vec::new() };
        // Everyone is asked twice a minute, and nearly always has it all.
        if data.numbers.iter().all(|(author, numbers)| theirs.get(author) >= Some(&numbers.highest())) {
            return Vec::new();
        }
        data.events.iter().filter(|(body, _)| lacks(theirs, body)).map(|(_, event)| event.clone()).collect()
    }

    /// May this peer be sent this server's history? Members may, and so may
    /// someone holding a valid invite.
    pub fn may_sync(&self, server: &ServerId, peer: &Key, invite: Option<&Invite>) -> bool {
        let Some(state) = self.servers.get(server).map(|d| &d.state) else { return false };
        if !state.is_founded() || state.banned.contains(peer) {
            return false;
        }
        state.members.contains_key(peer)
            || invite.is_some_and(|i| {
                i.server == *server
                    && i.verify().is_ok()
                    && i.expires_ms > now_ms()
                    && state.members.contains_key(&i.issuer)
                    && state.still_good_for(i, peer)
            })
    }

    /// Everyone who shares a server with us.
    pub fn known_members(&self) -> BTreeSet<Key> {
        let me = self.me();
        self.my_servers()
            .iter()
            .filter_map(|id| self.server(id))
            .flat_map(|s| s.members.keys().copied())
            .filter(|k| *k != me)
            .collect()
    }

    pub fn set_peer_hint(&self, peer: &Key, hint: &[u8]) -> Result<()> {
        self.store.set_peer(peer, hint)
    }

    pub fn peer_hint(&self, peer: &Key) -> Option<Vec<u8>> {
        self.store.peer(peer).ok().flatten()
    }
}

/// Whether someone who has all of these does not have that one.
pub(super) fn lacks(theirs: &VersionVector, body: &Body) -> bool {
    body.seq > theirs.get(&body.author).copied().unwrap_or(0)
}
