//! One member's copy of every server they belong to.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use iroh_base::SecretKey;

use crate::state::replay;
use crate::store::Store;
use crate::{Action, Body, EventId, Invite, Key, ServerId, ServerState, SignedEvent, now_ms};

/// For each author, the highest event number such that all earlier ones are here.
pub type VersionVector = BTreeMap<Key, u64>;

/// What a batch from a peer changed.
#[derive(Debug, Default)]
pub struct Ingested {
    /// Events that were new to this copy.
    pub new: Vec<SignedEvent>,
    /// Our own join, when this batch completed one.
    pub joined: Option<SignedEvent>,
}

/// Events dated further ahead than this are refused as a broken clock.
const MAX_CLOCK_SKEW_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Default)]
struct ServerData {
    events: BTreeMap<EventId, (Body, SignedEvent)>,
    state: ServerState,
    /// Position of the last event the state has seen.
    latest: (u64, EventId),
}

impl ServerData {
    fn ordered(&self) -> Vec<(EventId, &Body, &SignedEvent)> {
        let mut all: Vec<_> = self.events.iter().map(|(id, (b, e))| (*id, b, e)).collect();
        all.sort_by_key(|(id, body, _)| (body.ts, *id));
        all
    }

    fn rebuild(&mut self, server: ServerId) {
        let order: Vec<_> = self.ordered().into_iter().map(|(id, b, _)| (id, b)).collect();
        let latest = order.last().map_or_else(Default::default, |(id, b)| (b.ts, *id));
        let state = replay(server, &order);
        (self.latest, self.state) = (latest, state);
    }

    /// Brings the state up to date after `new` events were stored. Events that
    /// all come after what we have are applied on top; anything out of order,
    /// and any removal (it reaches backwards), means replaying from the start.
    fn update(&mut self, server: ServerId, new: &[EventId]) {
        let mut added: Vec<_> = new.iter().filter_map(|id| Some((self.events.get(id)?.0.ts, *id))).collect();
        added.sort();
        let replay_needed = added.first().is_some_and(|first| *first < self.latest)
            || new
                .iter()
                .any(|id| matches!(self.events.get(id), Some((b, _)) if matches!(b.action, Action::Remove { .. })));
        if replay_needed {
            return self.rebuild(server);
        }
        for (ts, id) in added {
            if let Some((body, _)) = self.events.get(&id)
                && self.state.check(&id, body).is_ok()
            {
                self.state.apply(id, body);
            }
            self.latest = (ts, id);
        }
    }
}

pub struct Node {
    store: Store,
    secret: SecretKey,
    servers: BTreeMap<ServerId, ServerData>,
    pending: BTreeMap<ServerId, Invite>,
}

impl Node {
    /// Opens the copy kept in `dir`, creating an identity on first use.
    pub fn open(dir: &Path) -> Result<Self> {
        let store = Store::open(dir)?;
        let secret = match store.meta("secret_key")? {
            Some(bytes) => {
                SecretKey::from_bytes(bytes.as_slice().try_into().context("the stored identity key is damaged")?)
            }
            None => {
                let secret = SecretKey::generate();
                store.set_meta("secret_key", &secret.to_bytes())?;
                secret
            }
        };
        let mut servers: BTreeMap<ServerId, ServerData> = BTreeMap::new();
        for (server, event) in store.events()? {
            let Ok(body) = event.decode() else { continue };
            servers.entry(server).or_default().events.insert(event.id(), (body, event));
        }
        let pending: BTreeMap<_, _> = store.pending()?.into_iter().map(|i| (i.server, i)).collect();
        for server in pending.keys() {
            servers.entry(*server).or_default();
        }
        for (server, data) in &mut servers {
            data.state.id = *server;
            data.rebuild(*server);
        }
        Ok(Self { store, secret, servers, pending })
    }

    pub fn secret_key(&self) -> SecretKey {
        self.secret.clone()
    }

    pub fn me(&self) -> Key {
        *self.secret.public().as_bytes()
    }

    pub fn display_name(&self) -> Option<String> {
        let bytes = self.store.meta("display_name").ok()??;
        String::from_utf8(bytes).ok()
    }

    /// Returns the events that tell each server about the new name.
    pub fn set_display_name(&mut self, name: &str) -> Result<Vec<(ServerId, SignedEvent)>> {
        let name = name.trim();
        ensure!(!name.is_empty(), "a name is needed");
        ensure!(name.chars().count() <= crate::state::MAX_NAME_CHARS, "that name is too long");
        ensure!(!name.chars().any(char::is_control), "that name has characters that cannot be shown");
        self.store.set_meta("display_name", name.as_bytes())?;
        let mut events = Vec::new();
        for server in self.my_servers() {
            let action = Action::SetName { display_name: name.to_owned() };
            events.push((server, self.append(server, action)?));
        }
        Ok(events)
    }

    pub fn server(&self, id: &ServerId) -> Option<&ServerState> {
        self.servers.get(id).map(|d| &d.state)
    }

    /// Servers this member currently belongs to, oldest name order.
    pub fn my_servers(&self) -> Vec<ServerId> {
        let me = self.me();
        let mut mine: Vec<_> = self
            .servers
            .iter()
            .filter(|(_, d)| d.state.members.contains_key(&me))
            .map(|(id, d)| (d.state.name.to_lowercase(), *id))
            .collect();
        mine.sort();
        mine.into_iter().map(|(_, id)| id).collect()
    }

    pub fn pending_invites(&self) -> Vec<Invite> {
        self.pending.values().cloned().collect()
    }

    pub fn create_server(&mut self, name: &str) -> Result<(ServerId, Vec<SignedEvent>)> {
        let display_name = self.display_name().context("choose your name first")?;
        let action = Action::CreateServer { name: name.to_owned(), display_name };
        let body = Body { server: None, author: self.me(), seq: 1, ts: now_ms(), action };
        let event = SignedEvent::sign(&body, &self.secret)?;
        let server = event.id();
        ServerState::new(server).check(&server, &body)?;
        self.insert(server, body, event.clone())?;
        let general = self.append(server, Action::CreateChannel { name: "general".into() })?;
        let lounge = self.append(server, Action::CreateVoiceChannel { name: "Lounge".into() })?;
        Ok((server, vec![event, general, lounge]))
    }

    pub fn create_channel(&mut self, server: ServerId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::CreateChannel { name: name.to_owned() })
    }

    pub fn create_voice_channel(&mut self, server: ServerId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::CreateVoiceChannel { name: name.to_owned() })
    }

    pub fn post(
        &mut self,
        server: ServerId,
        channel: EventId,
        text: &str,
        reply_to: Option<EventId>,
    ) -> Result<SignedEvent> {
        self.append(server, Action::Post { channel, text: text.to_owned(), reply_to })
    }

    pub fn edit(&mut self, server: ServerId, target: EventId, text: &str) -> Result<SignedEvent> {
        self.append(server, Action::Edit { target, text: text.to_owned() })
    }

    pub fn delete(&mut self, server: ServerId, target: EventId) -> Result<SignedEvent> {
        self.append(server, Action::Delete { target })
    }

    /// Adds the reaction, or takes it back if it is already yours.
    pub fn toggle_reaction(&mut self, server: ServerId, target: EventId, emoji: &str) -> Result<SignedEvent> {
        let me = self.me();
        let on = !self
            .server(&server)
            .and_then(|s| s.message(&target))
            .is_some_and(|m| m.reactions.get(emoji).is_some_and(|who| who.contains(&me)));
        self.append(server, Action::React { target, emoji: emoji.to_owned(), on })
    }

    pub fn remove_member(&mut self, server: ServerId, member: Key, ban: bool) -> Result<SignedEvent> {
        let after_seq = self.servers.get(&server).map_or(0, |d| {
            d.events.values().filter(|(b, _)| b.author == member).map(|(b, _)| b.seq).max().unwrap_or(0)
        });
        self.append(server, Action::Remove { member, after_seq, ban })
    }

    pub fn unban(&mut self, server: ServerId, member: Key) -> Result<SignedEvent> {
        self.append(server, Action::Unban { member })
    }

    pub fn set_admin(&mut self, server: ServerId, member: Key, admin: bool) -> Result<SignedEvent> {
        self.append(server, Action::SetAdmin { member, admin })
    }

    pub fn leave(&mut self, server: ServerId) -> Result<SignedEvent> {
        self.append(server, Action::Leave)
    }

    pub fn invite(&self, server: ServerId, valid_for_ms: u64) -> Result<Invite> {
        let me = self.me();
        ensure!(self.server(&server).is_some_and(|s| s.members.contains_key(&me)), "you are not a member");
        // Dated after everything we have seen, including any removal.
        let issued = self.servers.get(&server).map_or(0, |d| d.latest.0 + 1).max(now_ms());
        Invite::new(server, &self.secret, issued, issued.saturating_add(valid_for_ms))
    }

    /// Remembers that we want to join. It completes once a member sends us the
    /// server's history.
    pub fn join(&mut self, invite: Invite) -> Result<()> {
        invite.verify()?;
        ensure!(invite.expires_ms > now_ms(), "that invite has expired");
        ensure!(self.display_name().is_some(), "choose your name first");
        let (server, me) = (invite.server, self.me());
        // Saved even if we think we are a member: we may have been removed
        // without hearing about it yet, and this invite gets us back.
        if self.server(&server).is_some_and(|s| s.banned.contains(&me)) {
            anyhow::bail!("you are banned from that server");
        }
        self.store.set_pending(&server, Some(&invite))?;
        self.pending.insert(server, invite);
        self.servers.entry(server).or_default().state.id = server;
        Ok(())
    }

    /// Takes events from a peer. Anything new should be passed on to others.
    pub fn ingest(&mut self, server: ServerId, events: Vec<SignedEvent>) -> Result<Ingested> {
        ensure!(self.servers.contains_key(&server), "we are not in that server");
        let latest_allowed = now_ms() + MAX_CLOCK_SKEW_MS;
        let mut new = Vec::new();
        let mut new_ids = Vec::new();
        let mut our_join = None;
        for event in events {
            let Ok(body) = event.verify() else { continue };
            let id = event.id();
            let belongs = body.server.map_or(id == server, |s| s == server);
            let known = self.servers[&server].events.contains_key(&id);
            if !belongs || known || body.ts > latest_allowed {
                continue;
            }
            self.store.add_event(&server, &id, &event)?;
            if let Some(data) = self.servers.get_mut(&server) {
                data.events.insert(id, (body, event.clone()));
            }
            new.push(event);
            new_ids.push(id);
        }
        if !new_ids.is_empty()
            && let Some(data) = self.servers.get_mut(&server)
        {
            data.update(server, &new_ids);
        }
        if let Some(invite) = self.pending.get(&server).cloned() {
            let me = self.me();
            let state = &self.servers[&server].state;
            let member = state.members.contains_key(&me);
            let dead =
                invite.expires_ms < now_ms() || state.banned.contains(&me) || !state.still_good_for(&invite, &me);
            if dead {
                self.clear_pending(server)?;
            } else if !member
                && let Some(display_name) = self.display_name()
                && let Ok(join) = self.append(server, Action::Join { invite, display_name })
            {
                our_join = Some(join);
                self.clear_pending(server)?;
            }
        }
        Ok(Ingested { new, joined: our_join })
    }

    /// The invite we are still waiting to use for `server`, if any.
    pub fn pending_invite(&self, server: &ServerId) -> Option<&Invite> {
        self.pending.get(server)
    }

    /// The invite we joined with, to show peers that have not seen our join.
    pub fn my_invite(&self, server: &ServerId) -> Option<Invite> {
        let me = self.me();
        self.servers.get(server)?.ordered().into_iter().rev().find_map(|(_, body, _)| match &body.action {
            Action::Join { invite, .. } if body.author == me => Some(invite.clone()),
            _ => None,
        })
    }

    /// For someone who has been removed: the history up to their removal, so
    /// they learn of it and nothing said afterwards.
    pub fn removal_history(&self, server: &ServerId, peer: &Key, theirs: &VersionVector) -> Option<Vec<SignedEvent>> {
        let data = self.servers.get(server)?;
        if data.state.members.contains_key(peer) || !data.state.removed.contains_key(peer) {
            return None;
        }
        let all = data.ordered();
        let end =
            all.iter().rposition(|(_, b, _)| matches!(b.action, Action::Remove { member, .. } if member == *peer))?;
        Some(
            all[..=end]
                .iter()
                .filter(|(_, b, _)| b.seq > theirs.get(&b.author).copied().unwrap_or(0))
                .map(|(_, _, e)| (*e).clone())
                .collect(),
        )
    }

    pub fn vector(&self, server: &ServerId) -> VersionVector {
        let mut seen: BTreeMap<Key, BTreeSet<u64>> = BTreeMap::new();
        for (body, _) in self.servers.get(server).into_iter().flat_map(|d| d.events.values()) {
            seen.entry(body.author).or_default().insert(body.seq);
        }
        seen.into_iter()
            .map(|(author, numbers)| {
                let mut top = 0;
                for n in numbers {
                    if n != top + 1 {
                        break;
                    }
                    top = n;
                }
                (author, top)
            })
            .collect()
    }

    /// Events a peer with `theirs` does not have yet, oldest first.
    pub fn missing_for(&self, server: &ServerId, theirs: &VersionVector) -> Vec<SignedEvent> {
        let Some(data) = self.servers.get(server) else { return Vec::new() };
        data.ordered()
            .into_iter()
            .filter(|(_, body, _)| body.seq > theirs.get(&body.author).copied().unwrap_or(0))
            .map(|(_, _, event)| event.clone())
            .collect()
    }

    /// May this peer be sent this server's history? Members may, and so may
    /// someone holding a valid invite.
    pub fn may_sync(&self, server: &ServerId, peer: &Key, invite: Option<&Invite>) -> bool {
        let Some(state) = self.server(server) else { return false };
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

    /// A preference kept on this computer only, such as the theme.
    pub fn setting(&self, key: &str) -> Option<String> {
        let bytes = self.store.meta(&format!("setting/{key}")).ok()??;
        String::from_utf8(bytes).ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.store.set_meta(&format!("setting/{key}"), value.as_bytes())
    }

    /// Stops waiting to join.
    pub fn cancel_join(&mut self, server: ServerId) -> Result<()> {
        self.clear_pending(server)
    }

    fn clear_pending(&mut self, server: ServerId) -> Result<()> {
        self.pending.remove(&server);
        self.store.set_pending(&server, None)
    }

    fn insert(&mut self, server: ServerId, body: Body, event: SignedEvent) -> Result<()> {
        let id = event.id();
        self.store.add_event(&server, &id, &event)?;
        let data = self.servers.entry(server).or_default();
        data.state.id = server;
        data.events.insert(id, (body, event));
        data.update(server, &[id]);
        Ok(())
    }

    /// Signs and stores one of our own events, if the rules allow it.
    fn append(&mut self, server: ServerId, action: Action) -> Result<SignedEvent> {
        let me = self.me();
        let data = self.servers.get(&server).context("unknown server")?;
        let seq = data.events.values().filter(|(b, _)| b.author == me).map(|(b, _)| b.seq).max();
        let latest = data.events.values().map(|(b, _)| b.ts).max().unwrap_or(0);
        let body =
            Body { server: Some(server), author: me, seq: seq.unwrap_or(0) + 1, ts: now_ms().max(latest + 1), action };
        let event = SignedEvent::sign(&body, &self.secret)?;
        data.state.check(&event.id(), &body)?;
        self.insert(server, body, event.clone())?;
        Ok(event)
    }
}

#[cfg(test)]
mod tests;
