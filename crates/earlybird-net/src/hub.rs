//! Keeps one connection to each member who is online and passes events along.
//!
//! Lock order: `peers`, then `told`, then `node`. `voice` and `screen` are each
//! taken on their own or after `peers`. None is held across an await.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use bytes::Bytes;
use earlybird_core::{Action, Invite, Key, Node, SecretKey, ServerId, SignedEvent, VideoFrame};
use iroh::endpoint::{Connection, PortmapperConfig, RecvStream, RelayMode, presets};
use iroh::{Endpoint, EndpointAddr, PublicKey};
use tokio::sync::mpsc;

use crate::screen::{Listing, Watcher, read_header, read_picture, write_pictures};
use crate::voice::{Datagram, PRESENCE_LIFETIME, Presence, VoiceSpot, both_members};
use crate::wire::{Frame, Want, read_frame, write_frame};
use crate::{AudioQueues, Command, Reach, Shared, Update, lock};

const ALPN: &[u8] = b"earlybird/1";
const TICK: Duration = Duration::from_secs(1);
/// How often someone watching a screen says so, and how much has arrived.
const WATCH_TICK: Duration = Duration::from_millis(100);
/// How often to ask everyone again, in case something was missed.
const RESYNC_TICKS: u32 = 30;
const DIAL_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_DIAL_WAIT: Duration = Duration::from_secs(60);
const BATCH_BYTES: usize = 512 * 1024;

struct Peer {
    frames: mpsc::UnboundedSender<Frame>,
    connection: Connection,
    dialer: Key,
    serial: u64,
    /// Invites they showed us, by server.
    invites: BTreeMap<ServerId, Invite>,
    /// Servers we have asked them about.
    asked: BTreeSet<ServerId>,
}

#[derive(Default)]
struct Dial {
    busy: bool,
    failures: u32,
    not_before: Option<Instant>,
}

struct Hub {
    shared: Arc<Shared>,
    endpoint: Endpoint,
    reach: Reach,
    me: Key,
    updates: async_channel::Sender<Update>,
    peers: Mutex<HashMap<Key, Peer>>,
    dials: Mutex<HashMap<Key, Dial>>,
    serial: AtomicU64,
    /// Who we have told that we are in voice.
    told: Mutex<BTreeSet<Key>>,
    heard: async_channel::Sender<(Key, u32, Vec<u8>)>,
    share_heard: async_channel::Sender<(u32, Vec<u8>)>,
}

pub(crate) fn run(
    shared: Arc<Shared>,
    secret: SecretKey,
    reach: Reach,
    commands: async_channel::Receiver<Command>,
    updates: async_channel::Sender<Update>,
    audio: AudioQueues,
    ready: std::sync::mpsc::Sender<Result<()>>,
) {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = ready.send(Err(error.into()));
            return;
        }
    };
    runtime.block_on(async move {
        let me = *secret.public().as_bytes();
        let endpoint = match bind(secret, reach).await {
            Ok(endpoint) => endpoint,
            Err(error) => {
                let _ = ready.send(Err(error));
                return;
            }
        };
        let hub = Arc::new(Hub {
            shared,
            endpoint,
            reach,
            me,
            updates,
            peers: Mutex::default(),
            dials: Mutex::default(),
            serial: AtomicU64::new(0),
            told: Mutex::default(),
            heard: audio.heard,
            share_heard: audio.share_heard,
        });
        *lock(&hub.shared.address) = Some(hub.address());
        let _ = ready.send(Ok(()));
        tokio::spawn({
            let hub = hub.clone();
            let said = audio.said;
            async move {
                while let Ok((number, packet)) = said.recv().await {
                    hub.send_audio(number, packet);
                }
            }
        });
        tokio::spawn({
            let hub = hub.clone();
            let said = audio.share_said;
            async move {
                while let Ok((number, packet)) = said.recv().await {
                    hub.send_share_audio(number, packet);
                }
            }
        });
        hub.main_loop(commands).await;
    });
}

async fn bind(secret: SecretKey, reach: Reach) -> Result<Endpoint> {
    let builder = match reach {
        Reach::Internet => Endpoint::builder(presets::N0),
        Reach::ThisComputer => Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")?
            .portmapper_config(PortmapperConfig::Disabled),
    };
    Ok(builder.secret_key(secret).alpns(vec![ALPN.to_vec()]).bind().await?)
}

impl Hub {
    async fn main_loop(self: Arc<Self>, commands: async_channel::Receiver<Command>) {
        let accept = tokio::spawn({
            let hub = self.clone();
            async move {
                while let Some(incoming) = hub.endpoint.accept().await {
                    let hub = hub.clone();
                    tokio::spawn(async move {
                        if let Ok(accepting) = incoming.accept()
                            && let Ok(connection) = accepting.await
                        {
                            hub.serve(connection, false).await;
                        }
                    });
                }
            }
        });
        let mut tick = tokio::time::interval(TICK);
        let mut ticks = 0u32;
        let mut watch_tick = tokio::time::interval(WATCH_TICK);
        loop {
            tokio::select! {
                _ = watch_tick.tick() => self.send_watch(),
                command = commands.recv() => match command {
                    Ok(Command::Publish { server, events }) => self.publish(server, &events, None),
                    Ok(Command::Resync) => {
                        lock(&self.dials).values_mut().for_each(|d| d.not_before = None);
                        self.hello_all();
                        self.dial_missing();
                    }
                    Ok(Command::Voice) => {
                        self.announce();
                        self.changed();
                    }
                    Ok(Command::Share { share, pictures }) => {
                        tokio::spawn(self.clone().send_pictures(share, pictures));
                    }
                    Ok(Command::ShareOver) => {
                        self.tell_voice(&Datagram::ShareOver);
                        self.changed();
                    }
                    Ok(Command::Watching) => {
                        self.send_watch();
                        self.changed();
                    }
                    Ok(Command::Unwatch(key)) => {
                        self.send_to(key, &Datagram::Unwatch);
                        self.changed();
                    }
                    Ok(Command::Stop) | Err(_) => break,
                },
                _ = tick.tick() => {
                    *lock(&self.shared.address) = Some(self.address());
                    self.dial_missing();
                    self.check_voice();
                    ticks = ticks.wrapping_add(1);
                    if ticks.is_multiple_of(RESYNC_TICKS) {
                        self.hello_all();
                    }
                }
            }
        }
        accept.abort();
        // Say goodbye, so nobody waits out our place in voice.
        if lock(&self.shared.screen).offer.take().is_some() {
            self.tell_voice(&Datagram::ShareOver);
        }
        lock(&self.shared.voice).mine = None;
        self.announce();
        let _ = tokio::time::timeout(Duration::from_secs(2), self.endpoint.close()).await;
    }

    fn address(&self) -> EndpointAddr {
        match self.reach {
            Reach::Internet => self.endpoint.addr(),
            Reach::ThisComputer => self
                .endpoint
                .bound_sockets()
                .into_iter()
                .fold(EndpointAddr::new(self.endpoint.id()), EndpointAddr::with_ip_addr),
        }
    }

    fn changed(&self) {
        let _ = self.updates.try_send(Update::Changed);
    }

    fn dial_missing(self: &Arc<Self>) {
        let targets = {
            let node = lock(&self.shared.node);
            let mut targets = node.known_members();
            targets.extend(node.pending_invites().iter().map(|i| i.issuer));
            targets
        };
        for key in targets {
            if key == self.me || lock(&self.peers).contains_key(&key) {
                continue;
            }
            let mut dials = lock(&self.dials);
            let dial = dials.entry(key).or_default();
            if dial.busy || dial.not_before.is_some_and(|at| Instant::now() < at) {
                continue;
            }
            dial.busy = true;
            tokio::spawn(self.clone().dial(key));
        }
    }

    async fn dial(self: Arc<Self>, key: Key) {
        let connection = match PublicKey::from_bytes(&key) {
            Ok(id) => {
                let address = lock(&self.shared.node)
                    .peer_hint(&key)
                    .and_then(|hint| parse_address(&hint, &key))
                    .unwrap_or_else(|| EndpointAddr::new(id));
                tokio::time::timeout(DIAL_TIMEOUT, self.endpoint.connect(address, ALPN)).await.ok().and_then(Result::ok)
            }
            Err(_) => None,
        };
        {
            let mut dials = lock(&self.dials);
            let dial = dials.entry(key).or_default();
            dial.busy = false;
            if connection.is_some() {
                *dial = Dial::default();
            } else {
                dial.failures += 1;
                let wait = Duration::from_secs(1 << dial.failures.min(6)).min(MAX_DIAL_WAIT);
                dial.not_before = Some(Instant::now() + wait);
            }
        }
        if let Some(connection) = connection {
            self.serve(connection, true).await;
        }
    }

    /// Runs one connection until it closes.
    async fn serve(self: Arc<Self>, connection: Connection, we_dialed: bool) {
        let key = *connection.remote_id().as_bytes();
        let streams = if we_dialed { connection.open_bi().await } else { connection.accept_bi().await };
        let Ok((mut send, mut recv)) = streams else { return };
        let (frames, mut queue) = mpsc::unbounded_channel();
        let dialer = if we_dialed { self.me } else { key };
        let Some(serial) = self.register(key, frames, connection.clone(), dialer) else {
            connection.close(0u32.into(), b"already connected");
            return;
        };
        let writer = tokio::spawn(async move {
            while let Some(frame) = queue.recv().await {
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
        self.hello(key);
        self.announce();
        while let Ok(frame) = read_frame(&mut recv).await {
            if let Err(error) = self.handle(key, frame) {
                tracing::warn!("ignored something from a peer: {error:#}");
            }
        }
        writer.abort();
        datagrams.abort();
        screens.abort();
        connection.close(0u32.into(), b"done");
        self.unregister(key, serial);
    }

    /// Keeps one connection per peer. When both sides dialed at once, both keep
    /// the one dialed by the smaller key.
    fn register(
        &self,
        key: Key,
        frames: mpsc::UnboundedSender<Frame>,
        connection: Connection,
        dialer: Key,
    ) -> Option<u64> {
        let mut peers = lock(&self.peers);
        if let Some(old) = peers.get(&key) {
            if old.dialer != dialer && old.dialer == self.me.min(key) && old.connection.close_reason().is_none() {
                return None;
            }
            old.connection.close(0u32.into(), b"replaced");
        }
        let serial = self.serial.fetch_add(1, Ordering::Relaxed);
        let peer = Peer { frames, connection, dialer, serial, invites: BTreeMap::new(), asked: BTreeSet::new() };
        peers.insert(key, peer);
        lock(&self.shared.online).insert(key);
        self.changed();
        Some(serial)
    }

    fn unregister(&self, key: Key, serial: u64) {
        let mut peers = lock(&self.peers);
        if peers.get(&key).is_some_and(|p| p.serial == serial) {
            peers.remove(&key);
            lock(&self.shared.online).remove(&key);
            lock(&self.shared.voice).others.remove(&key);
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

    fn hello_all(&self) {
        let keys: Vec<_> = lock(&self.peers).keys().copied().collect();
        keys.into_iter().for_each(|key| self.hello(key));
    }

    /// Asks `key` for what we lack, naming only servers they belong to (or
    /// invited us to), so nobody learns about our other servers.
    fn hello(&self, key: Key) {
        let mut peers = lock(&self.peers);
        let Some(peer) = peers.get_mut(&key) else { return };
        let node = lock(&self.shared.node);
        let want =
            |node: &Node, server: ServerId, invite: Option<Invite>| Want { server, have: node.vector(&server), invite };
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
        let _ = peer.frames.send(Frame::Hello { address, wants });
    }

    fn handle(&self, from: Key, frame: Frame) -> Result<()> {
        match frame {
            Frame::Hello { address, wants } => self.on_hello(from, address, wants),
            Frame::Events { server, events } => self.on_events(from, server, events),
            Frame::Peers(hints) => self.on_peers(hints),
        }
    }

    fn on_hello(&self, from: Key, address: Vec<u8>, wants: Vec<Want>) -> Result<()> {
        let mut ask_back = false;
        {
            let mut peers = lock(&self.peers);
            let Some(peer) = peers.get_mut(&from) else { return Ok(()) };
            let node = lock(&self.shared.node);
            let mut trusted = node.known_members().contains(&from);
            for want in wants {
                if node.may_sync(&want.server, &from, want.invite.as_ref()) {
                    trusted = true;
                    if let Some(invite) = want.invite {
                        peer.invites.insert(want.server, invite);
                    }
                    send_events(&peer.frames, want.server, node.missing_for(&want.server, &want.have));
                    ask_back |= !peer.asked.contains(&want.server);
                    let hints = member_hints(&node, &want.server, &from);
                    if !hints.is_empty() {
                        let _ = peer.frames.send(Frame::Peers(hints));
                    }
                } else if let Some(history) = node.removal_history(&want.server, &from, &want.have) {
                    send_events(&peer.frames, want.server, history);
                }
            }
            if trusted && parse_address(&address, &from).is_some() {
                node.set_peer_hint(&from, &address)?;
            }
        }
        if ask_back {
            self.hello(from);
        }
        Ok(())
    }

    fn on_events(&self, from: Key, server: ServerId, events: Vec<SignedEvent>) -> Result<()> {
        let result = {
            let peers = lock(&self.peers);
            let Some(peer) = peers.get(&from) else { return Ok(()) };
            let mut node = lock(&self.shared.node);
            let we_asked = node.pending_invite(&server).is_some_and(|i| i.issuer == from);
            let they_may =
                node.my_servers().contains(&server) && node.may_sync(&server, &from, peer.invites.get(&server));
            if !(we_asked || they_may) {
                return Ok(());
            }
            node.ingest(server, events)?
        };
        if !result.new.is_empty() {
            self.publish(server, &result.new, Some(from));
            self.changed();
        }
        if let Some(join) = result.joined {
            self.publish(server, &[join], None);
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
            if known.contains(&key) && node.peer_hint(&key).is_none() && parse_address(&hint, &key).is_some() {
                node.set_peer_hint(&key, &hint)?;
            }
        }
        Ok(())
    }

    /// Tells members of the server we are talking in that we are there, and
    /// anyone we told before who should no longer think so that we are gone.
    fn announce(&self) {
        let mine = lock(&self.shared.voice).mine;
        let share = lock(&self.shared.screen).offer.as_ref().map(|offer| offer.share);
        let sharing = mine.zip(share).map(|(spot, share)| encode(&Datagram::Sharing { channel: spot.tag(), share }));
        let peers = lock(&self.peers);
        let mut told = lock(&self.told);
        let now: BTreeSet<Key> = match mine {
            Some(spot) => {
                let node = lock(&self.shared.node);
                peers.keys().filter(|key| both_members(&node, &spot.server, key)).copied().collect()
            }
            None => BTreeSet::new(),
        };
        let here = mine.map(|spot| encode(&Datagram::Here(spot)));
        for (key, peer) in peers.iter() {
            // Datagrams can be lost; both of these are repeated or time out.
            if let Some(here) = here.as_ref().filter(|_| now.contains(key)) {
                let _ = peer.connection.send_datagram(here.clone());
                if let Some(sharing) = &sharing {
                    let _ = peer.connection.send_datagram(sharing.clone());
                }
            } else if told.contains(key) {
                let _ = peer.connection.send_datagram(encode(&Datagram::Gone));
            }
        }
        *told = now;
    }

    /// Once a second: leave a channel we may no longer be in, forget people not
    /// heard from, and repeat where we are.
    fn check_voice(&self) {
        let mine = lock(&self.shared.voice).mine;
        if let Some(spot) = mine
            && !both_members(&lock(&self.shared.node), &spot.server, &self.me)
        {
            lock(&self.shared.voice).mine = None;
            self.changed();
        }
        let expired = {
            let mut voice = lock(&self.shared.voice);
            let before = voice.others.len();
            voice.others.retain(|_, p| p.heard.elapsed() < PRESENCE_LIFETIME);
            voice.others.len() != before
        };
        if expired {
            self.changed();
        }
        self.check_screens();
        self.announce();
    }

    /// Once a second: end sharing and watching outside voice, forget shares and watchers not heard from, and measure
    /// how much is being lost on the way to watchers.
    fn check_screens(&self) {
        let in_voice = lock(&self.shared.voice).mine.is_some();
        let peers = lock(&self.peers);
        let mut screen = lock(&self.shared.screen);
        let mut changed = false;
        if !in_voice {
            changed |= screen.offer.take().is_some() | screen.watching.take().is_some();
        }
        let listed = screen.listings.len();
        screen.listings.retain(|_, listing| listing.heard.elapsed() < PRESENCE_LIFETIME);
        changed |= screen.listings.len() != listed;
        if let Some(watching) = &screen.watching
            && !screen.listings.contains_key(&watching.from)
        {
            screen.watching = None;
            changed = true;
        }
        if let Some(offer) = &mut screen.offer {
            let watching = offer.watchers.len();
            offer.watchers.retain(|_, watcher| watcher.heard.elapsed() < PRESENCE_LIFETIME);
            changed |= offer.watchers.len() != watching;
            let (mut sent, mut lost) = (0, 0);
            for (key, watcher) in &mut offer.watchers {
                let Some(peer) = peers.get(key) else { continue };
                let stats = peer.connection.stats();
                let now = (stats.sent_packets, stats.lost_packets);
                let before = std::mem::replace(&mut watcher.packets, now);
                if before.0 > 0 {
                    sent += now.0.saturating_sub(before.0);
                    lost += now.1.saturating_sub(before.1);
                }
            }
            offer.loss = if sent == 0 { 0.0 } else { lost as f32 / sent as f32 };
        }
        if changed {
            self.changed();
        }
    }

    fn on_datagram(&self, from: Key, bytes: &[u8]) {
        let Ok(datagram) = postcard::from_bytes::<Datagram>(bytes) else { return };
        match datagram {
            Datagram::Here(spot) => {
                if !both_members(&lock(&self.shared.node), &spot.server, &from) {
                    return;
                }
                let presence = Presence { spot, heard: Instant::now() };
                let before = lock(&self.shared.voice).others.insert(from, presence);
                if before.is_none_or(|p| p.spot != spot) {
                    self.changed();
                }
            }
            Datagram::Gone => {
                if lock(&self.shared.voice).others.remove(&from).is_some() {
                    self.changed();
                }
            }
            Datagram::Audio { channel, number, packet } => {
                let Some(spot) = self.listening_to(&from, channel) else { return };
                if both_members(&lock(&self.shared.node), &spot.server, &from) {
                    let _ = self.heard.try_send((from, number, packet));
                }
            }
            Datagram::Sharing { channel, share } => {
                // Only from someone known to be in voice, which took membership.
                if !lock(&self.shared.voice).others.contains_key(&from) {
                    return;
                }
                let listing = Listing { share, channel, heard: Instant::now() };
                let before = lock(&self.shared.screen).listings.insert(from, listing);
                if before.is_none_or(|b| (b.share, b.channel) != (share, channel)) {
                    self.changed();
                }
            }
            Datagram::ShareOver => {
                let mut screen = lock(&self.shared.screen);
                let listed = screen.listings.remove(&from).is_some();
                if screen.watching.as_ref().is_some_and(|w| w.from == from) {
                    screen.watching = None;
                }
                drop(screen);
                if listed {
                    self.changed();
                }
            }
            Datagram::Watch { share, arrived, key_wanted } => self.on_watch(from, share, arrived, key_wanted),
            Datagram::Unwatch => {
                let removed = lock(&self.shared.screen).offer.as_mut().and_then(|o| o.watchers.remove(&from));
                if removed.is_some() {
                    self.changed();
                }
            }
            Datagram::ShareAudio { share, number, packet } => {
                let watching = lock(&self.shared.screen).watching.as_ref().map(|w| (w.from, w.share));
                if watching == Some((from, share)) {
                    let _ = self.share_heard.try_send((number, packet));
                }
            }
        }
    }

    /// Someone wants our screen, or says how it is arriving. Only members in our voice channel get it.
    fn on_watch(&self, from: Key, share: u32, arrived: u32, key_wanted: bool) {
        let spot = {
            let voice = lock(&self.shared.voice);
            let Some(mine) = voice.mine else { return };
            if !voice.others.get(&from).is_some_and(|p| p.spot.same_channel(&mine)) {
                return;
            }
            mine
        };
        if !both_members(&lock(&self.shared.node), &spot.server, &from) {
            return;
        }
        let Some(connection) = lock(&self.peers).get(&from).map(|p| p.connection.clone()) else { return };
        let mut screen = lock(&self.shared.screen);
        let Some(offer) = screen.offer.as_mut().filter(|offer| offer.share == share) else { return };
        let mut new = false;
        let watcher = offer.watchers.entry(from).or_insert_with(|| {
            let (watcher, pictures) = Watcher::new();
            tokio::spawn(async move {
                if let Err(error) = write_pictures(connection, share, pictures).await {
                    tracing::debug!("stopped sending a screen: {error:#}");
                }
            });
            new = true;
            watcher
        });
        watcher.report(arrived, key_wanted);
        drop(screen);
        if new {
            self.changed();
        }
    }

    /// Passes our share's pictures to those watching, until it ends.
    async fn send_pictures(self: Arc<Self>, share: u32, pictures: async_channel::Receiver<Arc<VideoFrame>>) {
        while let Ok(picture) = pictures.recv().await {
            match lock(&self.shared.screen).offer.as_mut() {
                Some(offer) if offer.share == share => offer.send(&picture),
                _ => break,
            }
        }
    }

    /// Reads a screen someone sends, if it is the one we asked for.
    async fn receive_screen(self: Arc<Self>, from: Key, mut stream: RecvStream) {
        let Ok(share) = read_header(&mut stream).await else { return };
        match lock(&self.shared.screen).watching.as_mut() {
            Some(watching) if (watching.from, watching.share) == (from, share) => watching.restart(),
            // Dropping the stream tells them to stop.
            _ => return,
        }
        while let Ok(picture) = read_picture(&mut stream).await {
            match lock(&self.shared.screen).watching.as_mut() {
                Some(watching) if (watching.from, watching.share) == (from, share) => watching.deliver(picture),
                _ => break,
            }
        }
    }

    /// Says we are watching, and how much has arrived.
    fn send_watch(&self) {
        let (from, datagram) = {
            let mut screen = lock(&self.shared.screen);
            let Some(watching) = screen.watching.as_mut() else { return };
            let key_wanted = watching.key_wanted();
            let datagram = Datagram::Watch { share: watching.share, arrived: watching.arrived, key_wanted };
            (watching.from, datagram)
        };
        self.send_to(from, &datagram);
    }

    fn send_to(&self, key: Key, datagram: &Datagram) {
        if let Some(peer) = lock(&self.peers).get(&key) {
            let _ = peer.connection.send_datagram(encode(datagram));
        }
    }

    /// Sends to everyone we told we are in voice.
    fn tell_voice(&self, datagram: &Datagram) {
        let peers = lock(&self.peers);
        let datagram = encode(datagram);
        for key in lock(&self.told).iter() {
            if let Some(peer) = peers.get(key) {
                let _ = peer.connection.send_datagram(datagram.clone());
            }
        }
    }

    /// Sends our shared screen's sound to those watching it.
    fn send_share_audio(&self, number: u32, packet: Vec<u8>) {
        let (share, watchers) = {
            let screen = lock(&self.shared.screen);
            let Some(offer) = &screen.offer else { return };
            (offer.share, offer.watchers.keys().copied().collect::<Vec<_>>())
        };
        let datagram = encode(&Datagram::ShareAudio { share, number, packet });
        let peers = lock(&self.peers);
        for key in watchers {
            if let Some(peer) = peers.get(&key) {
                let _ = peer.connection.send_datagram(datagram.clone());
            }
        }
    }

    /// Our own place in voice, if `from` is in the same channel.
    fn listening_to(&self, from: &Key, channel: [u8; 8]) -> Option<VoiceSpot> {
        let voice = lock(&self.shared.voice);
        let mine = voice.mine?;
        let theirs = voice.others.get(from)?.spot;
        (mine.tag() == channel && mine.same_channel(&theirs)).then_some(mine)
    }

    /// Sends our audio to everyone in the same channel who can hear.
    fn send_audio(&self, number: u32, packet: Vec<u8>) {
        let (spot, listeners) = {
            let voice = lock(&self.shared.voice);
            let Some(mine) = voice.mine else { return };
            let listeners: Vec<Key> = voice
                .others
                .iter()
                .filter(|(_, p)| p.spot.same_channel(&mine) && !p.spot.deafened)
                .map(|(key, _)| *key)
                .collect();
            (mine, listeners)
        };
        let datagram = encode(&Datagram::Audio { channel: spot.tag(), number, packet });
        let peers = lock(&self.peers);
        let node = lock(&self.shared.node);
        for key in listeners {
            if both_members(&node, &spot.server, &key)
                && let Some(peer) = peers.get(&key)
            {
                // Lost audio is filled in at the other end.
                let _ = peer.connection.send_datagram(datagram.clone());
            }
        }
    }

    /// Sends events to every connected member of `server` except `except`.
    fn publish(&self, server: ServerId, events: &[SignedEvent], except: Option<Key>) {
        let peers = lock(&self.peers);
        let node = lock(&self.shared.node);
        for (key, peer) in peers.iter() {
            if Some(*key) == except {
                continue;
            }
            if node.may_sync(&server, key, peer.invites.get(&server)) {
                send_events(&peer.frames, server, events.to_vec());
                continue;
            }
            // Someone these events removed still needs to hear about it.
            let removal: Vec<_> = events
                .iter()
                .filter(|e| matches!(e.verify(), Ok(b) if matches!(b.action, Action::Remove { member, .. } if member == *key)))
                .cloned()
                .collect();
            if !removal.is_empty() {
                send_events(&peer.frames, server, removal);
            }
        }
    }
}

fn encode(datagram: &Datagram) -> Bytes {
    postcard::to_stdvec(datagram).map(Bytes::from).unwrap_or_default()
}

/// Sends events in batches. An empty list is still sent: it tells someone
/// joining that they now have everything.
fn send_events(frames: &mpsc::UnboundedSender<Frame>, server: ServerId, events: Vec<SignedEvent>) {
    let mut batch = Vec::new();
    let mut size = 0;
    for event in events {
        size += event.bytes.len() + event.sig.len();
        batch.push(event);
        if size >= BATCH_BYTES {
            let _ = frames.send(Frame::Events { server, events: std::mem::take(&mut batch) });
            size = 0;
        }
    }
    let _ = frames.send(Frame::Events { server, events: batch });
}

fn member_hints(node: &Node, server: &ServerId, except: &Key) -> Vec<(Key, Vec<u8>)> {
    node.server(server)
        .into_iter()
        .flat_map(|s| s.members.keys())
        .filter(|key| *key != except)
        .filter_map(|key| Some((*key, node.peer_hint(key)?)))
        .collect()
}

/// An address is only believed if it is for the key it is filed under.
fn parse_address(bytes: &[u8], key: &Key) -> Option<EndpointAddr> {
    postcard::from_bytes::<EndpointAddr>(bytes).ok().filter(|a| a.id.as_bytes() == key)
}
