//! Peer-to-peer syncing. Copies connect straight to each other with iroh, which
//! identifies both ends by their keys and encrypts what passes between them.

mod hub;
mod screen;
mod voice;
mod wire;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use anyhow::{Context, Result, ensure};
use earlybird_core::{ChannelKind, EventId, Key, Node, ServerId, SignedEvent, VideoFrame};
use iroh::EndpointAddr;

pub use voice::{VoiceMember, VoiceSpot};

pub use wire::InviteCode;

/// How long a new invite works.
pub const INVITE_LIFETIME_MS: u64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Anywhere. Uses iroh's public relays and address lookup to find each
    /// other, then connects directly where the two networks allow it.
    Internet,
    /// This computer only, nothing contacted outside it. For testing.
    ThisComputer,
}

#[derive(Debug, Clone)]
pub enum Update {
    /// Messages, members or who is online changed.
    Changed,
    /// We are now a member of this server.
    Joined(ServerId),
}

pub(crate) enum Command {
    Publish {
        server: ServerId,
        events: Vec<SignedEvent>,
    },
    /// What we want from others changed.
    Resync,
    /// Tell others where we are in voice.
    Voice,
    /// Send these pictures to whoever watches the share with this id.
    Share {
        share: u32,
        pictures: async_channel::Receiver<Arc<VideoFrame>>,
    },
    /// Tell those in voice that our share has ended.
    ShareOver,
    /// Ask at once to be sent the screen we are now watching.
    Watching,
    Unwatch(Key),
    Stop,
}

/// What the screens and the network both use.
pub(crate) struct Shared {
    node: Mutex<Node>,
    online: Mutex<BTreeSet<Key>>,
    /// Our address, as invite codes carry it.
    address: Mutex<Option<EndpointAddr>>,
    voice: Mutex<voice::VoiceBoard>,
    screen: Mutex<screen::ScreenBoard>,
}

/// Audio on its way in and out.
pub(crate) struct AudioQueues {
    /// (who, number, packet) from the others in our voice channel.
    pub heard: async_channel::Sender<(Key, u32, Vec<u8>)>,
    /// (number, packet) of our own, to send them.
    pub said: async_channel::Receiver<(u32, Vec<u8>)>,
    /// (number, packet) of the sound of the screen we are watching.
    pub share_heard: async_channel::Sender<(u32, Vec<u8>)>,
    /// (number, packet) of our shared screen's sound, to send to those watching.
    pub share_said: async_channel::Receiver<(u32, Vec<u8>)>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A running copy of Earlybird: local data plus its connections.
pub struct Client {
    shared: Arc<Shared>,
    commands: async_channel::Sender<Command>,
    updates: async_channel::Receiver<Update>,
    heard: async_channel::Receiver<(Key, u32, Vec<u8>)>,
    said: async_channel::Sender<(u32, Vec<u8>)>,
    share_heard: async_channel::Receiver<(u32, Vec<u8>)>,
    share_said: async_channel::Sender<(u32, Vec<u8>)>,
    thread: Option<JoinHandle<()>>,
}

impl Client {
    pub fn start(dir: &Path, reach: Reach) -> Result<Self> {
        let node = Node::open(dir)?;
        let secret = node.secret_key();
        let shared = Arc::new(Shared {
            node: Mutex::new(node),
            online: Mutex::default(),
            address: Mutex::default(),
            voice: Mutex::default(),
            screen: Mutex::default(),
        });
        let (commands, command_queue) = async_channel::unbounded();
        let (update_queue, updates) = async_channel::unbounded();
        // Old audio is worthless, so these are short and drop what does not fit.
        let (heard_queue, heard) = async_channel::bounded(200);
        let (said, said_queue) = async_channel::bounded(50);
        let (share_heard_queue, share_heard) = async_channel::bounded(200);
        let (share_said, share_said_queue) = async_channel::bounded(50);
        let audio = AudioQueues {
            heard: heard_queue,
            said: said_queue,
            share_heard: share_heard_queue,
            share_said: share_said_queue,
        };
        let (ready, started) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new().name("earlybird-net".into()).spawn({
            let shared = shared.clone();
            move || hub::run(shared, secret, reach, command_queue, update_queue, audio, ready)
        })?;
        started.recv().context("the network stopped while starting")??;
        Ok(Self { shared, commands, updates, heard, said, share_heard, share_said, thread: Some(thread) })
    }

    /// This copy's data. Let go of it quickly: syncing waits for it.
    pub fn node(&self) -> MutexGuard<'_, Node> {
        lock(&self.shared.node)
    }

    /// Fires when there is something new to show.
    pub fn updates(&self) -> async_channel::Receiver<Update> {
        self.updates.clone()
    }

    pub fn is_online(&self, key: &Key) -> bool {
        lock(&self.shared.online).contains(key)
    }

    /// Makes a change to a server and sends it to whoever should have it.
    pub fn act(&self, server: ServerId, change: impl FnOnce(&mut Node) -> Result<SignedEvent>) -> Result<()> {
        let event = change(&mut self.node())?;
        self.send(Command::Publish { server, events: vec![event] });
        Ok(())
    }

    pub fn set_display_name(&self, name: &str) -> Result<()> {
        let changes = self.node().set_display_name(name)?;
        for (server, event) in changes {
            self.send(Command::Publish { server, events: vec![event] });
        }
        Ok(())
    }

    pub fn create_server(&self, name: &str) -> Result<ServerId> {
        Ok(self.node().create_server(name)?.0)
    }

    pub fn invite_code(&self, server: ServerId) -> Result<String> {
        let invite = self.node().invite(server, INVITE_LIFETIME_MS)?;
        let address = lock(&self.shared.address).clone().context("still starting, try again in a moment")?;
        InviteCode { invite, address }.encode()
    }

    /// Asks to join. It completes once whoever made the invite is reachable.
    pub fn join(&self, code: &str) -> Result<ServerId> {
        let InviteCode { invite, address } = InviteCode::parse(code)?;
        let server = invite.server;
        ensure!(address.id.as_bytes() == &invite.issuer, "the invite has been altered");
        {
            let mut node = self.node();
            ensure!(invite.issuer != node.me(), "that is your own invite");
            node.set_peer_hint(&invite.issuer, &postcard::to_stdvec(&address)?)?;
            node.join(invite)?;
        }
        self.send(Command::Resync);
        Ok(server)
    }

    /// Joins a voice channel, leaving any other. Others are told; the sound
    /// itself goes through `voice_heard` and `voice_said`.
    pub fn join_voice(&self, server: ServerId, channel: EventId, muted: bool, deafened: bool) -> Result<()> {
        {
            let node = self.node();
            let state = node.server(&server).context("no such server")?;
            ensure!(state.members.contains_key(&node.me()), "you are not a member");
            ensure!(state.channel(&channel).is_some_and(|c| c.kind == ChannelKind::Voice), "no such voice channel");
        }
        // Screens are shared within a channel.
        self.stop_sharing();
        self.stop_watching();
        lock(&self.shared.voice).mine = Some(VoiceSpot { server, channel, muted, deafened });
        self.send(Command::Voice);
        Ok(())
    }

    pub fn leave_voice(&self) {
        self.stop_sharing();
        self.stop_watching();
        lock(&self.shared.voice).mine = None;
        self.send(Command::Voice);
    }

    /// Shows others whether we are muted or deafened.
    pub fn set_voice_flags(&self, muted: bool, deafened: bool) {
        if let Some(mine) = lock(&self.shared.voice).mine.as_mut() {
            (mine.muted, mine.deafened) = (muted, deafened);
        }
        self.send(Command::Voice);
    }

    /// Where we are in voice. Becomes `None` if we are removed from the server.
    pub fn voice(&self) -> Option<VoiceSpot> {
        lock(&self.shared.voice).mine
    }

    /// The others in a voice channel.
    pub fn voice_members(&self, server: ServerId, channel: EventId) -> Vec<VoiceMember> {
        let mut members: Vec<_> = lock(&self.shared.voice)
            .others
            .iter()
            .filter(|(_, p)| p.spot.server == server && p.spot.channel == channel)
            .map(|(key, p)| VoiceMember { key: *key, muted: p.spot.muted, deafened: p.spot.deafened })
            .collect();
        let node = self.node();
        members.retain(|m| voice::both_members(&node, &server, &m.key));
        members
    }

    /// Audio from the others in our voice channel: (who, number, packet).
    pub fn voice_heard(&self) -> async_channel::Receiver<(Key, u32, Vec<u8>)> {
        self.heard.clone()
    }

    /// Takes our own audio to the others in our voice channel: (number, packet).
    pub fn voice_said(&self) -> async_channel::Sender<(u32, Vec<u8>)> {
        self.said.clone()
    }

    /// Offers our screen to the voice channel we are in. `pictures` go to whoever watches, and `request_key` is called
    /// when a watcher needs a key frame.
    pub fn start_sharing(
        &self,
        pictures: async_channel::Receiver<Arc<VideoFrame>>,
        request_key: impl Fn() + Send + Sync + 'static,
    ) -> Result<()> {
        ensure!(self.voice().is_some(), "join a voice channel first");
        let mut id = [0; 4];
        getrandom::fill(&mut id).context("no random numbers")?;
        let share = u32::from_le_bytes(id);
        lock(&self.shared.screen).offer = Some(screen::Offer::new(share, Arc::new(request_key)));
        self.send(Command::Share { share, pictures });
        self.send(Command::Voice);
        Ok(())
    }

    pub fn stop_sharing(&self) {
        if lock(&self.shared.screen).offer.take().is_some() {
            self.send(Command::ShareOver);
        }
    }

    pub fn sharing(&self) -> bool {
        lock(&self.shared.screen).offer.is_some()
    }

    /// How many are watching our screen, and the part of the packets to them lost over the last second.
    pub fn watchers(&self) -> (usize, f32) {
        lock(&self.shared.screen).offer.as_ref().map_or((0, 0.0), |offer| (offer.watchers.len(), offer.loss))
    }

    /// Who in a voice channel is sharing their screen.
    pub fn sharers(&self, server: ServerId, channel: EventId) -> Vec<Key> {
        let members = self.voice_members(server, channel);
        let screen = lock(&self.shared.screen);
        members
            .into_iter()
            .map(|member| member.key)
            .filter(|key| screen.listings.get(key).is_some_and(|listing| listing.channel == channel[..8]))
            .collect()
    }

    /// Watches the screen of someone in our voice channel. Their pictures arrive on the returned channel, which closes
    /// when their share ends.
    pub fn watch(&self, key: Key) -> Result<async_channel::Receiver<Arc<VideoFrame>>> {
        let spot = self.voice().context("join their voice channel first")?;
        ensure!(self.sharers(spot.server, spot.channel).contains(&key), "they are not sharing their screen");
        self.stop_watching();
        // Sound left over from another screen is not this one's.
        while self.share_heard.try_recv().is_ok() {}
        let (sender, pictures) = async_channel::bounded(64);
        {
            let mut screen = lock(&self.shared.screen);
            let share = screen.listings.get(&key).context("they stopped sharing")?.share;
            screen.watching = Some(screen::Watching::new(key, share, sender));
        }
        self.send(Command::Watching);
        Ok(pictures)
    }

    pub fn stop_watching(&self) {
        let watching = lock(&self.shared.screen).watching.take();
        if let Some(watching) = watching {
            self.send(Command::Unwatch(watching.from));
        }
    }

    /// Whose screen we are watching.
    pub fn watching(&self) -> Option<Key> {
        lock(&self.shared.screen).watching.as_ref().map(|watching| watching.from)
    }

    /// Sound from the screen we are watching: (number, packet).
    pub fn share_heard(&self) -> async_channel::Receiver<(u32, Vec<u8>)> {
        self.share_heard.clone()
    }

    /// Takes our shared screen's sound to those watching it: (number, packet).
    pub fn share_said(&self) -> async_channel::Sender<(u32, Vec<u8>)> {
        self.share_said.clone()
    }

    fn send(&self, command: Command) {
        // Only fails once the network has stopped, and then there is no one to tell.
        let _ = self.commands.try_send(command);
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
