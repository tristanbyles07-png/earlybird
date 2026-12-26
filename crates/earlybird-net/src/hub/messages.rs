//! Passing on what happens on servers and in private conversations.

use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::Result;
use earlybird_core::{Checked, CheckedLetters, Invite, Key, Node, ServerId, SignedEvent};

use super::{Hub, Peer, parse_address};
use crate::outbox::Outbox;
use crate::wire::{Frame, Want};
use crate::{Update, lock};

const BATCH_BYTES: usize = 512 * 1024;
/// No way to reach someone takes more than this to write down.
const MAX_ADDRESS: usize = 4096;

impl Hub {
    pub(super) fn hello_all(&self) {
        let keys: Vec<_> = lock(&self.peers).keys().copied().collect();
        keys.into_iter().for_each(|key| self.hello(key));
    }

    /// Asks `key` for what we lack, naming only servers they belong to (or
    /// invited us to), so nobody learns about our other servers.
    pub(super) fn hello(&self, key: Key) {
        let mut peers = lock(&self.peers);
        let Some(peer) = peers.get_mut(&key) else { return };
        let node = lock(&self.shared.node);
        let want = |node: &Node, server: ServerId, invite: Option<Invite>| Want {
            server,
            have: node.have(&server, &key),
            invite,
        };
        let mut wants = Vec::new();
        for server in node.my_servers() {
            if node.may_sync(&server, &key, peer.invites.get(&server)) {
                let invite = node.pending_invite(&server).cloned().or_else(|| node.my_invite(&server));
                wants.push(want(&node, server, invite));
            }
        }
        for invite in node.pending_invites() {
            if invite.issuer == key && !wants.iter().any(|w| w.server == invite.server) {
                wants.push(want(&node, invite.server, Some(invite)));
            }
        }
        peer.asked.extend(wants.iter().map(|w| w.server));
        let address = postcard::to_stdvec(&self.address()).unwrap_or_default();
        peer.frames.send(Frame::Hello { address, wants });
        if node.contacts().contains(&key) {
            peer.frames.send(Frame::Talks(node.talk_counts(&key)));
        }
    }

    pub(super) fn handle(self: &Arc<Self>, from: Key, frame: Frame) -> Result<()> {
        match frame {
            Frame::Hello { address, wants } => self.on_hello(from, address, wants),
            Frame::Events { server, events } => self.on_events(from, server, events),
            Frame::Peers(hints) => self.on_peers(hints),
            Frame::Talks(counts) => {
                if lock(&self.shared.node).check_counts(&from, &counts)? {
                    if let Some(peer) = lock(&self.peers).get_mut(&from) {
                        peer.sent.clear();
                    }
                    self.deliver();
                }
                Ok(())
            }
            Frame::Letters(letters) => {
                // The slow part, without holding on to the node.
                let letters = CheckedLetters::new(letters);
                let (got, new) = lock(&self.shared.node).take_letters(from, letters)?;
                if let Some(peer) = lock(&self.peers).get(&from).filter(|_| !got.is_empty()) {
                    peer.frames.send(Frame::Got(got));
                }
                if new {
                    self.deliver();
                    self.changed();
                }
                Ok(())
            }
            Frame::Got(ids) => {
                lock(&self.shared.node).letters_arrived(&from, &ids)?;
                self.changed();
                Ok(())
            }
            Frame::Guest(said) => self.on_guest(from, said),
            Frame::Friend(said) => {
                let (result, friends) = {
                    let mut node = lock(&self.shared.node);
                    let before = node.is_friend(&from);
                    let result = node.take_friending(from, said)?;
                    (result, !before && node.is_friend(&from))
                };
                if let Some(reply) = result.reply
                    && let Some(peer) = lock(&self.peers).get(&from)
                {
                    peer.frames.send(Frame::Friend(reply));
                }
                if friends {
                    self.tell_friend(&from);
                    self.hello(from);
                    self.deliver();
                    self.tell_status();
                }
                if let Some(news) = result.news {
                    let _ = self.updates.try_send(Update::Friend(from, news));
                }
                if result.changed {
                    self.changed();
                }
                Ok(())
            }
            Frame::Read { place, reads } => {
                let (heard, new) = lock(&self.shared.node).take_reads(from, place, reads)?;
                if let Some(peer) = lock(&self.peers).get(&from) {
                    peer.frames.send(Frame::ReadHeard(heard));
                }
                if new {
                    self.changed();
                }
                Ok(())
            }
            Frame::ReadHeard(messages) => lock(&self.shared.node).reads_heard(&from, &messages),
            Frame::Bird(bird) => {
                if lock(&self.shared.node).take_bird(from, bird)? {
                    self.changed();
                }
                Ok(())
            }
        }
    }

    /// Lets people into private channels, or puts them out, where their roles have changed or run out.
    pub(super) fn tend(&self) {
        match lock(&self.shared.node).tend_channels() {
            Ok(false) => return,
            Ok(true) => {}
            Err(error) => tracing::warn!("cannot tend the private channels: {error:#}"),
        }
        self.deliver();
        self.changed();
    }

    /// Hands everyone connected the letters we have for them, and those they can hold for people who are away.
    pub(super) fn deliver(&self) {
        let mut peers = lock(&self.peers);
        let online: BTreeSet<Key> = peers.keys().copied().collect();
        let node = lock(&self.shared.node);
        for (key, peer) in peers.iter_mut() {
            let (mut batch, mut size) = (Vec::new(), 0);
            if !peer.frames.has_room() {
                continue;
            }
            for (id, letter) in node.letters_for(key, &online, &peer.sent) {
                peer.sent.insert(id);
                size += letter.event.bytes.len() + letter.to.len() * 32 + 100;
                batch.push(letter);
                if size >= BATCH_BYTES {
                    peer.frames.send(Frame::Letters(std::mem::take(&mut batch)));
                    size = 0;
                    if !peer.frames.has_room() {
                        break;
                    }
                }
            }
            if !batch.is_empty() {
                peer.frames.send(Frame::Letters(batch));
            }
        }
    }

    /// Tells everyone connected which messages of theirs we have read. What they do not hear of now they are told the next
    /// time we meet.
    pub(super) fn tell_reads(&self) {
        let mut peers = lock(&self.peers);
        let node = lock(&self.shared.node);
        for (key, peer) in peers.iter_mut() {
            for (place, mut reads) in node.reads_for(key) {
                reads.retain(|(message, _)| !peer.told.contains(message));
                if reads.is_empty() || !peer.frames.has_room() {
                    continue;
                }
                peer.told.extend(reads.iter().map(|(message, _)| *message));
                peer.frames.send(Frame::Read { place, reads });
            }
        }
    }

    fn on_hello(&self, from: Key, address: Vec<u8>, wants: Vec<Want>) -> Result<()> {
        let mut ask_back = false;
        {
            let mut peers = lock(&self.peers);
            let Some(peer) = peers.get_mut(&from) else { return Ok(()) };
            let mut node = lock(&self.shared.node);
            let mut trusted = node.to_reach().contains(&from);
            for want in wants {
                if node.may_sync(&want.server, &from, want.invite.as_ref()) {
                    trusted = true;
                    let ours = want.have.get(&self.me).copied().unwrap_or(0);
                    node.note_known(&want.server, from, ours)?;
                    if node.heard_count(&want.server, &want.have)? {
                        self.changed();
                    }
                    if let Some(invite) = want.invite {
                        peer.invites.insert(want.server, invite);
                    }
                    if !peer.frames.is_busy() {
                        send_events(&peer.frames, want.server, node.missing_for(&want.server, &want.have));
                    }
                    ask_back |= !peer.asked.contains(&want.server);
                    let hints = member_hints(&node, &want.server, &from);
                    if !hints.is_empty() {
                        peer.frames.send(Frame::Peers(hints));
                    }
                } else if let Some(history) = node
                    .end_of(&want.server, &from, want.invite.as_ref(), &want.have)
                    .or_else(|| node.removal_history(&want.server, &from, &want.have))
                {
                    send_events(&peer.frames, want.server, history);
                }
            }
            if trusted && address.len() <= MAX_ADDRESS && parse_address(&address, &from).is_some() {
                node.set_peer_hint(&from, &address)?;
            }
        }
        if ask_back {
            self.hello(from);
        }
        Ok(())
    }

    fn on_events(&self, from: Key, server: ServerId, events: Vec<SignedEvent>) -> Result<()> {
        // Whether we asked them for these, or else whether they may tell us.
        let welcome = |peer: &Peer, node: &Node| {
            let we_asked = node.pending_invite(&server).is_some_and(|i| i.issuer == from);
            let they_may =
                || node.my_servers().contains(&server) && node.may_sync(&server, &from, peer.invites.get(&server));
            (we_asked || they_may()).then_some(we_asked)
        };
        {
            let peers = lock(&self.peers);
            let Some(peer) = peers.get(&from) else { return Ok(()) };
            if welcome(peer, &lock(&self.shared.node)).is_none() {
                return Ok(());
            }
        }
        // The slow part. The screen would wait for it, if we held on to the node meanwhile.
        let last = size_of(&events) < BATCH_BYTES;
        let events = Checked::all(events);
        let result = {
            let peers = lock(&self.peers);
            let Some(peer) = peers.get(&from) else { return Ok(()) };
            let mut node = lock(&self.shared.node);
            let Some(we_asked) = welcome(peer, &node) else { return Ok(()) };
            node.ingest(server, events, we_asked && last)?
        };
        for who in &result.over {
            if lock(&self.over).insert((server, *who)) {
                tracing::warn!("someone sends more than we take in");
                let _ = self.updates.try_send(Update::TooMuch(server, *who));
            }
        }
        if !result.new.is_empty() {
            self.publish(server, &result.new, Some(from));
            self.tend();
            self.changed();
        }
        if !result.ours.is_empty() {
            self.publish(server, &result.ours, None);
        }
        if result.joined {
            let _ = self.updates.try_send(Update::Joined(server));
            self.changed();
            self.hello_all();
        }
        Ok(())
    }

    fn on_peers(&self, hints: Vec<(Key, Vec<u8>)>) -> Result<()> {
        let node = lock(&self.shared.node);
        let known = node.known_members();
        for (key, hint) in hints {
            let new = known.contains(&key) && node.peer_hint(&key).is_none();
            if new && hint.len() <= MAX_ADDRESS && parse_address(&hint, &key).is_some() {
                node.set_peer_hint(&key, &hint)?;
            }
        }
        Ok(())
    }

    /// Sends events to every connected member of `server` except `except`.
    pub(super) fn publish(&self, server: ServerId, events: &[SignedEvent], except: Option<Key>) {
        let peers = lock(&self.peers);
        let node = lock(&self.shared.node);
        for (key, peer) in peers.iter() {
            if Some(*key) == except {
                continue;
            }
            let invite = peer.invites.get(&server);
            if node.may_sync(&server, key, invite) || node.is_to_hear_of_the_end(&server, key, invite) {
                send_events(&peer.frames, server, events.to_vec());
                continue;
            }
            // Someone these events removed still needs to hear about it.
            let removal: Vec<_> = events.iter().filter(|event| event.puts_out(key)).cloned().collect();
            if !removal.is_empty() {
                send_events(&peer.frames, server, removal);
            }
        }
    }
}

fn size_of(events: &[SignedEvent]) -> usize {
    events.iter().map(|e| e.bytes.len() + e.sig.len()).sum()
}

/// Sends events in batches. Only the last is smaller than `BATCH_BYTES`, and it
/// is sent even when empty: it tells someone joining that they now have
/// everything. To someone with too much still waiting, the rest is not sent. They
/// ask again in half a minute.
fn send_events(frames: &Outbox, server: ServerId, events: Vec<SignedEvent>) {
    let mut batch = Vec::new();
    let mut size = 0;
    for event in events {
        if !frames.has_room() {
            return;
        }
        size += event.bytes.len() + event.sig.len();
        batch.push(event);
        if size >= BATCH_BYTES {
            frames.send(Frame::Events { server, events: std::mem::take(&mut batch) });
            size = 0;
        }
    }
    frames.send(Frame::Events { server, events: batch });
}

fn member_hints(node: &Node, server: &ServerId, except: &Key) -> Vec<(Key, Vec<u8>)> {
    node.server(server)
        .into_iter()
        .flat_map(|s| s.members.keys())
        .filter(|key| *key != except)
        .filter_map(|key| Some((*key, node.peer_hint(key)?)))
        .collect()
}
