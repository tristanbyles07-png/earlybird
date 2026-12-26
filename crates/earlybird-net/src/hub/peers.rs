//! Reaching the others, and keeping one connection to each.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use earlybird_core::Key;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::{EndpointAddr, PublicKey};
use tokio::sync::Semaphore;

use super::{ALPN, Dial, Hub, Peer, parse_address};
use crate::outbox::Outbox;
use crate::wire::{read_frame, write_frame};
use crate::{files, lock, picture};

const DIAL_TIMEOUT: Duration = Duration::from_secs(15);
/// Two connections made within this long of each other were made at once, by both sides.
const AT_ONCE: Duration = Duration::from_secs(3);
/// Most shared folders sent to one person at once.
const MAX_SENDING: usize = 4;
/// Most people connected to us whom we do not know.
const MAX_STRANGERS: usize = 32;

impl Hub {
    pub(super) fn dial_missing(self: &Arc<Self>) {
        let targets = {
            let node = lock(&self.shared.node);
            let mut targets = node.to_reach();
            targets.extend(node.pending_invites().iter().map(|i| i.issuer));
            targets.extend(self.to_visit());
            targets
        };
        for key in targets {
            if key == self.me || lock(&self.peers).contains_key(&key) {
                continue;
            }
            let mut dials = lock(&self.dials);
            let dial = dials.entry(key).or_default();
            if !dial.is_due() {
                continue;
            }
            dial.busy = true;
            tokio::spawn(self.clone().dial(key));
        }
    }

    pub(super) async fn dial(self: Arc<Self>, key: Key) {
        let connection = match PublicKey::from_bytes(&key) {
            Ok(id) => {
                let known = || lock(&self.shared.node).peer_hint(&key).and_then(|hint| parse_address(&hint, &key));
                let address = self.visited_address(&key).or_else(known).unwrap_or_else(|| EndpointAddr::new(id));
                tokio::time::timeout(DIAL_TIMEOUT, self.endpoint.connect(address, ALPN)).await.ok().and_then(Result::ok)
            }
            Err(_) => None,
        };
        {
            let mut dials = lock(&self.dials);
            let dial = dials.entry(key).or_default();
            if connection.is_some() {
                *dial = Dial::default();
            } else {
                dial.failed();
            }
        }
        if let Some(connection) = connection
            && let Ok(streams) = connection.open_bi().await
        {
            self.serve(connection, streams, true).await;
        }
    }

    /// Runs one connection until it closes.
    pub(super) async fn serve(
        self: Arc<Self>,
        connection: Connection,
        (mut send, mut recv): (SendStream, RecvStream),
        we_dialed: bool,
    ) {
        let key = *connection.remote_id().as_bytes();
        let (frames, mut queue) = Outbox::new(Some(connection.clone()));
        let dialer = if we_dialed { self.me } else { key };
        let Some(serial) = self.register(key, frames, connection.clone(), dialer) else {
            connection.close(0u32.into(), b"already connected");
            return;
        };
        let writer = tokio::spawn(async move {
            while let Some(frame) = queue.next().await {
                if write_frame(&mut send, &frame).await.is_err() {
                    break;
                }
            }
        });
        let datagrams = tokio::spawn({
            let (hub, connection) = (self.clone(), connection.clone());
            async move {
                while let Ok(bytes) = connection.read_datagram().await {
                    hub.on_datagram(key, &bytes);
                }
            }
        });
        let screens = tokio::spawn({
            let (hub, connection) = (self.clone(), connection.clone());
            async move {
                while let Ok(stream) = connection.accept_uni().await {
                    tokio::spawn(hub.clone().receive_screen(key, stream));
                }
            }
        });
        let pictures = tokio::spawn({
            let (hub, connection) = (self.clone(), connection.clone());
            async move {
                let shares = Arc::new(Semaphore::new(MAX_SENDING));
                // One at a time, so nobody can make us read out many at once.
                while let Ok((send, mut recv)) = connection.accept_bi().await {
                    let Ok(id) = picture::read_request(&mut recv).await else { continue };
                    if id == files::FILES {
                        if let Ok(permit) = shares.clone().try_acquire_owned() {
                            tokio::spawn(hub.clone().send_files(key, send, recv, permit));
                        }
                        continue;
                    }
                    let data = {
                        let node = lock(&hub.shared.node);
                        node.may_have_picture(&key, &id).then(|| node.picture(&id)).flatten()
                    };
                    let _ = picture::answer(send, data).await;
                }
            }
        });
        self.hello(key);
        self.tell_friend(&key);
        self.greet(&key);
        self.announce();
        self.deliver();
        self.tell_reads();
        while let Ok(frame) = read_frame(&mut recv).await {
            // From a later version: what we do not know we can do without.
            let Some(frame) = frame else { continue };
            if let Err(error) = self.handle(key, frame) {
                tracing::warn!("ignored something from a peer: {error:#}");
            }
        }
        writer.abort();
        datagrams.abort();
        screens.abort();
        pictures.abort();
        connection.close(0u32.into(), b"done");
        self.unregister(key, serial);
        // Whoever is left may hold what is for them.
        self.deliver();
    }

    /// Keeps one connection per peer. When both sides dialed at once, both keep
    /// the one dialed by the smaller key. Someone who dials later than that has
    /// lost the old one, as when their PC died: we may not have noticed yet.
    fn register(&self, key: Key, frames: Outbox, connection: Connection, dialer: Key) -> Option<u64> {
        let mut peers = lock(&self.peers);
        if let Some(old) = peers.get(&key) {
            let at_once = old.dialer != dialer && old.since.elapsed() < AT_ONCE;
            if at_once && old.dialer == self.me.min(key) && old.connection.close_reason().is_none() {
                return None;
            }
            old.connection.close(0u32.into(), b"replaced");
        }
        if dialer == key {
            self.part_with_a_stranger(&mut peers, &key);
        }
        let serial = self.serial.fetch_add(1, Ordering::Relaxed);
        let peer = Peer {
            frames,
            connection,
            dialer,
            since: Instant::now(),
            serial,
            invites: BTreeMap::new(),
            asked: BTreeSet::new(),
            sent: BTreeSet::new(),
            told: BTreeSet::new(),
        };
        peers.insert(key, peer);
        lock(&self.shared.online).insert(key);
        // They may look there by now.
        lock(&self.shared.mail).never.remove(&key);
        self.mind_mail();
        self.changed();
        Some(serial)
    }

    /// Anyone may connect, as whoever holds an invite or our friend code is someone new. But if a crowd of strangers does,
    /// the one who has been here longest goes: those who have business here are through with it in a moment.
    fn part_with_a_stranger(&self, peers: &mut HashMap<Key, Peer>, new: &Key) {
        let node = lock(&self.shared.node);
        let mut known = node.to_reach();
        {
            let board = lock(&self.shared.guests);
            known.extend(board.guests.keys());
            known.extend(board.visit.iter().flat_map(|visit| visit.people.keys().chain([&visit.host.key])));
        }
        if known.contains(new) {
            return;
        }
        let stranger = |(key, peer): &(&Key, &Peer)| !known.contains(*key) && peer.invites.is_empty();
        let strangers: Vec<_> = peers.iter().filter(stranger).map(|(key, peer)| (peer.since, *key)).collect();
        if strangers.len() >= MAX_STRANGERS
            && let Some((_, key)) = strangers.into_iter().min()
            && let Some(peer) = peers.get(&key)
        {
            // The end of its connection has it cleared away.
            peer.connection.close(0u32.into(), b"too many strangers");
        }
    }

    fn unregister(&self, key: Key, serial: u64) {
        let mut peers = lock(&self.peers);
        if peers.get(&key).is_some_and(|p| p.serial == serial) {
            peers.remove(&key);
            lock(&self.shared.online).remove(&key);
            self.mind_mail();
            lock(&self.shared.voice).others.remove(&key);
            // They show their pass again if they come back.
            lock(&self.shared.guests).guests.remove(&key);
            lock(&self.shared.status).forget(&key);
            lock(&self.told).remove(&key);
            {
                let mut screen = lock(&self.shared.screen);
                screen.listings.remove(&key);
                if screen.watching.as_ref().is_some_and(|w| w.from == key) {
                    screen.watching = None;
                }
                if let Some(offer) = &mut screen.offer {
                    offer.watchers.remove(&key);
                }
            }
            self.changed();
        }
    }
}
