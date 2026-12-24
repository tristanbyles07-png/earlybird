//! Peer-to-peer syncing. Copies connect straight to each other with iroh, which
//! identifies both ends by their keys and encrypts what passes between them.

mod book;
#[cfg(test)]
mod compat;
mod files;
mod guest;
mod hub;
mod line;
mod picture;
mod screen;
pub mod update;
mod voice;
mod wire;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use anyhow::{Context, Result, ensure};
use earlybird_core::share::{free_place, free_space};
use earlybird_core::{
    Backup, ChannelKind, EventId, FriendNews, Key, Node, PictureId, Pictures, PutOut, ServerId, ShareId,
    Shared as SharedFiles, SignedEvent, Ticket, VideoFrame, now_ms,
};
use iroh::EndpointAddr;

pub use files::{Download, DownloadNow, DownloadState};
pub use guest::Visiting;
pub use screen::Ask;
pub use voice::{Status, VoiceMember, VoiceSpot};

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
    /// More of a shared folder has arrived, or someone started or stopped fetching one of ours.
    Files,
    /// Someone in our voice channel, or we ourselves, played this soundboard sound.
    Sound(PictureId),
    /// Someone asks to be our friend, or has agreed to be.
    Friend(Key, FriendNews),
    /// We are no longer let into the call we were a guest in.
    VisitOver,
}

pub(crate) enum Command {
    Publish {
        server: ServerId,
        events: Vec<SignedEvent>,
    },
    /// There is something new in a conversation.
    Letters,
    /// What we want from others changed.
    Resync,
    /// Tell others where we are in voice.
    Voice,
    /// Tell everyone our status.
    Status,
    /// Play a soundboard sound to our voice channel.
    Sound(PictureId),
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
    /// Leave a short invite in the address book, and answer with its text.
    LeaveInvite {
        server: ServerId,
        answer: async_channel::Sender<Result<String>>,
    },
    /// Leave our friend code in the address book, or a new one, and answer with its text.
    FriendCode {
        fresh: bool,
        answer: async_channel::Sender<Result<String>>,
    },
    /// Ask whoever this friend code leads to.
    AskFriend {
        text: String,
        words: String,
        answer: async_channel::Sender<Result<Key>>,
    },
    /// How things stand with someone has changed.
    Friend(Key),
    /// Our name or pictures have changed.
    Looks,
    /// There may be a download to start.
    Files,
    /// Remove what is left of a download that was given up, once nothing writes there.
    ClearParts {
        what: SharedFiles,
        into: PathBuf,
        busy: Arc<tokio::sync::Mutex<()>>,
    },
    /// Look up what a short invite stands for.
    ReadInvite {
        text: String,
        answer: async_channel::Sender<Result<InviteCode>>,
    },
    /// Leave an invitation to the call we are in, and answer with its text.
    InviteGuest {
        answer: async_channel::Sender<Result<String>>,
    },
    /// Use such an invitation.
    Visit {
        text: String,
        answer: async_channel::Sender<Result<Visiting>>,
    },
    /// We have left the call we were a guest in.
    EndVisit(Box<guest::Visit>),
    PutOut(Box<PutOut>),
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
    status: Mutex<voice::StatusBoard>,
    files: Mutex<files::Board>,
    guests: Mutex<guest::Board>,
}

impl Shared {
    pub fn save_downloads(&self) -> Result<()> {
        // Not both locks at once.
        let downloads = postcard::to_stdvec(&lock(&self.files).downloads())?;
        lock(&self.node).set_downloads(&downloads)
    }
}

/// 20 ms of our voice: its number, the packet, and a smaller one for those whose connection is weak, if there is one.
pub type Said = (u32, Vec<u8>, Option<Vec<u8>>);

/// Audio on its way in and out.
pub(crate) struct AudioQueues {
    /// (who, number, packet) from the others in our voice channel.
    pub heard: async_channel::Sender<(Key, u32, Vec<u8>)>,
    /// Our own, to send them.
    pub said: async_channel::Receiver<Said>,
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
    reach: Reach,
    network: Network,
}

/// The connections, on a thread of their own, and the queues to and from them.
struct Network {
    commands: async_channel::Sender<Command>,
    updates: async_channel::Receiver<Update>,
    heard: async_channel::Receiver<(Key, u32, Vec<u8>)>,
    said: async_channel::Sender<Said>,
    share_heard: async_channel::Receiver<(u32, Vec<u8>)>,
    share_said: async_channel::Sender<(u32, Vec<u8>)>,
    thread: Option<JoinHandle<()>>,
}

impl Network {
    fn start(shared: Arc<Shared>, reach: Reach) -> Result<Self> {
        let secret = lock(&shared.node).secret_key();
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
        let thread = std::thread::Builder::new()
            .name("earlybird-net".into())
            .spawn(move || hub::run(shared, secret, reach, command_queue, update_queue, audio, ready))?;
        started.recv().context("the network stopped while starting")??;
        Ok(Self { commands, updates, heard, said, share_heard, share_said, thread: Some(thread) })
    }

    /// Says goodbye and waits until every connection is closed.
    fn stop(&mut self) {
        let _ = self.commands.try_send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Client {
    pub fn start(dir: &Path, reach: Reach) -> Result<Self> {
        let node = Node::open(dir)?;
        let downloads: Vec<Download> =
            node.downloads().and_then(|stored| postcard::from_bytes(&stored).ok()).unwrap_or_default();
        let fetches = downloads.into_iter().map(|one| (one.what.id, files::Fetch::new(one))).collect();
        let shared = Arc::new(Shared {
            node: Mutex::new(node),
            online: Mutex::default(),
            address: Mutex::default(),
            voice: Mutex::default(),
            screen: Mutex::default(),
            status: Mutex::default(),
            files: Mutex::new(files::Board { fetches, ..Default::default() }),
            guests: Mutex::default(),
        });
        let network = Network::start(shared.clone(), reach)?;
        Ok(Self { shared, reach, network })
    }

    /// Becomes the person in `backup`, on a copy that has not been used yet. The network knows us by our key, so it
    /// starts again: `updates` and the audio queues have to be asked for anew.
    pub fn restore(&mut self, backup: &Backup) -> Result<()> {
        ensure!(
            self.node().is_unused(),
            "a backup can only be restored before you add a friend, or make or join a server"
        );
        self.network.stop();
        let restored = self.node().restore(backup);
        self.network = Network::start(self.shared.clone(), self.reach)?;
        restored
    }

    /// This copy's data. Let go of it quickly: syncing waits for it.
    pub fn node(&self) -> MutexGuard<'_, Node> {
        lock(&self.shared.node)
    }

    /// Fires when there is something new to show.
    pub fn updates(&self) -> async_channel::Receiver<Update> {
        self.network.updates.clone()
    }

    pub fn is_online(&self, key: &Key) -> bool {
        lock(&self.shared.online).contains(key)
    }

    /// Makes a change to a server or a conversation and sends it to whoever should have it.
    pub fn act(&self, server: ServerId, change: impl FnOnce(&mut Node) -> Result<SignedEvent>) -> Result<()> {
        let mut node = self.node();
        let event = change(&mut node)?;
        let talk = node.talk(&server).is_some();
        drop(node);
        self.send(if talk { Command::Letters } else { Command::Publish { server, events: vec![event] } });
        Ok(())
    }

    /// Starts a conversation or changes who is in one, and lets them know.
    pub fn arrange<T>(&self, change: impl FnOnce(&mut Node) -> Result<T>) -> Result<T> {
        let result = change(&mut self.node())?;
        self.send(Command::Letters);
        // To reach people we only talk with.
        self.send(Command::Resync);
        Ok(result)
    }

    pub fn set_display_name(&self, name: &str) -> Result<()> {
        let changes = self.node().set_display_name(name)?;
        for (server, event) in changes {
            self.send(Command::Publish { server, events: vec![event] });
        }
        self.send(Command::Looks);
        Ok(())
    }

    /// Changes the pictures we go by. They must have been added to `node` first.
    pub fn set_my_pictures(&self, pictures: Pictures) -> Result<()> {
        let changes = self.node().set_my_pictures(pictures)?;
        for (server, event) in changes {
            self.send(Command::Publish { server, events: vec![event] });
        }
        self.send(Command::Looks);
        Ok(())
    }

    /// Our friend code, such as Earlybird/@KJEvSVbhk, made if there is none yet. The answer comes once it can be used.
    /// With `fresh`, a new one takes its place.
    pub fn friend_code(&self, fresh: bool) -> async_channel::Receiver<Result<String>> {
        let (answer, result) = async_channel::bounded(1);
        self.send(Command::FriendCode { fresh, answer });
        result
    }

    /// Asks someone to be our friend, by their code. The answer is who that is: theirs may take until we meet.
    pub fn ask_friend(&self, code: &str, words: &str) -> async_channel::Receiver<Result<Key>> {
        let (answer, result) = async_channel::bounded(1);
        self.send(Command::AskFriend { text: code.to_owned(), words: words.to_owned(), answer });
        result
    }

    /// Changes how things stand with someone, and lets them know.
    pub fn befriend(&self, key: Key, change: impl FnOnce(&mut Node) -> Result<()>) -> Result<()> {
        change(&mut self.node())?;
        self.send(Command::Friend(key));
        Ok(())
    }

    pub fn create_server(&self, name: &str) -> Result<ServerId> {
        Ok(self.node().create_server(name)?.0)
    }

    /// Makes a short invite, such as Earlybird/KJEvSVbhk. The answer comes once it can be used.
    pub fn short_invite(&self, server: ServerId) -> async_channel::Receiver<Result<String>> {
        let (answer, result) = async_channel::bounded(1);
        self.send(Command::LeaveInvite { server, answer });
        result
    }

    /// Finds out what an invite says, short or long.
    pub fn read_invite(&self, text: &str) -> async_channel::Receiver<Result<InviteCode>> {
        let (answer, result) = async_channel::bounded(1);
        if Ticket::is_one(text) {
            self.send(Command::ReadInvite { text: text.to_owned(), answer });
        } else {
            let _ = answer.try_send(InviteCode::parse(text));
        }
        result
    }

    /// An invite with everything in it, which needs no address book.
    pub fn invite_code(&self, server: ServerId) -> Result<String> {
        let invite = self.node().invite(server, INVITE_LIFETIME_MS)?;
        let address = lock(&self.shared.address).clone().context("still starting, try again in a moment")?;
        InviteCode { invite, address }.encode()
    }

    /// Asks to join, and waits while the invite is looked up.
    pub fn join(&self, text: &str) -> Result<ServerId> {
        self.accept(self.read_invite(text).recv_blocking().context("the network has stopped")??)
    }

    /// Asks to join. It completes once whoever made the invite is reachable.
    pub fn accept(&self, code: InviteCode) -> Result<ServerId> {
        self.accept_or_look(code, false)
    }

    /// Fetches a server to look at, without joining it yet.
    pub fn look(&self, code: InviteCode) -> Result<ServerId> {
        self.accept_or_look(code, true)
    }

    /// Joins a server we have looked at.
    pub fn enter(&self, server: ServerId) -> Result<()> {
        let events = self.node().enter(server)?;
        self.send(Command::Publish { server, events });
        self.send(Command::Resync);
        Ok(())
    }

    fn accept_or_look(&self, code: InviteCode, only_look: bool) -> Result<ServerId> {
        let InviteCode { invite, address } = code;
        let server = invite.server;
        ensure!(address.id.as_bytes() == &invite.issuer, "the invite has been altered");
        {
            let mut node = self.node();
            ensure!(invite.issuer != node.me(), "that is your own invite");
            node.set_peer_hint(&invite.issuer, &postcard::to_stdvec(&address)?)?;
            node.join(invite)?;
            if only_look && !node.my_servers().contains(&server) {
                node.look(server)?;
            }
        }
        self.send(Command::Resync);
        Ok(server)
    }

    /// Fetches something `from` shares, into `folder`. It goes on whenever they are online, until all of it is here.
    pub fn download(&self, from: Key, what: SharedFiles, folder: &Path) -> Result<()> {
        ensure!(from != self.node().me(), "that is on this computer already");
        let free = free_space(folder).with_context(|| format!("cannot use {}", folder.display()))?;
        ensure!(what.bytes < free, "there is not enough room on that disk");
        let into = free_place(folder, &what.name, what.folder)?;
        // So that nothing else takes its place.
        if what.folder {
            std::fs::create_dir(&into)?;
        } else {
            std::fs::File::create_new(files::part_of(&into))?;
        }
        let (id, missed) = (what.id, Vec::new());
        let download = Download { what, from, into, state: DownloadState::Going, missed };
        self.change_downloads(|board| {
            if let Some(mut old) = board.fetches.insert(id, files::Fetch::new(download)) {
                old.stop();
            }
        })
    }

    pub fn downloads(&self) -> Vec<DownloadNow> {
        lock(&self.shared.files).fetches.values().map(files::Fetch::now).collect()
    }

    pub fn download_of(&self, id: &ShareId) -> Option<DownloadNow> {
        lock(&self.shared.files).fetches.get(id).map(files::Fetch::now)
    }

    pub fn pause_download(&self, id: &ShareId) -> Result<()> {
        self.change_downloads(|board| {
            if let Some(fetch) = board.fetches.get_mut(id) {
                fetch.stop();
                fetch.download.state = DownloadState::Paused;
            }
        })
    }

    /// Goes on with one that is paused or has failed.
    pub fn resume_download(&self, id: &ShareId) -> Result<()> {
        self.change_downloads(|board| {
            if let Some(fetch) = board.fetches.get_mut(id) {
                (fetch.failures, fetch.not_before) = (0, None);
                fetch.download.state = DownloadState::Going;
            }
        })
    }

    /// Takes a download off the list. Files that have arrived entirely stay; what is left of others goes.
    pub fn forget_download(&self, id: &ShareId) -> Result<()> {
        let mut gone = None;
        self.change_downloads(|board| gone = board.fetches.remove(id))?;
        if let Some(mut fetch) = gone {
            fetch.stop();
            if fetch.download.state != DownloadState::Done {
                let Download { what, into, .. } = fetch.download;
                self.send(Command::ClearParts { what, into, busy: fetch.busy });
            }
        }
        Ok(())
    }

    fn change_downloads(&self, change: impl FnOnce(&mut files::Board)) -> Result<()> {
        change(&mut lock(&self.shared.files));
        self.shared.save_downloads()?;
        self.send(Command::Files);
        Ok(())
    }

    /// Who is fetching something we share, right now.
    pub fn fetching_from_us(&self, id: &ShareId) -> Vec<Key> {
        let board = lock(&self.shared.files);
        board.sending.iter().filter(|(share, _)| share == id).map(|(_, who)| *who).collect()
    }

    /// Joins a voice channel, leaving any other. Others are told; the sound
    /// itself goes through `voice_heard` and `voice_said`.
    pub fn join_voice(&self, server: ServerId, channel: EventId, muted: bool, deafened: bool) -> Result<()> {
        let visiting = self.visiting().is_some_and(|place| (place.server, place.channel) == (server, channel));
        if !visiting {
            let node = self.node();
            let state = node.server(&server).context("no such server")?;
            ensure!(state.members.contains_key(&node.me()), "you are not a member");
            let room = state.channel(&channel).filter(|c| c.kind == ChannelKind::Voice);
            let room = room.context("no such voice channel")?;
            ensure!(state.is_open(room, now_ms()), "that channel is only open while its event goes on");
        }
        // Screens are shared within a channel.
        self.stop_sharing();
        self.stop_watching();
        if !visiting {
            self.end_visit();
        }
        lock(&self.shared.voice).mine = Some(VoiceSpot { server, channel, muted, deafened });
        self.send(Command::Voice);
        Ok(())
    }

    pub fn leave_voice(&self) {
        self.stop_sharing();
        self.stop_watching();
        lock(&self.shared.voice).mine = None;
        self.send(Command::Voice);
        self.end_visit();
    }

    /// Makes an invitation to the voice channel we are in, such as Earlybird/+KJEvSVbhk, for people who are not on the
    /// server. It works for 12 hours, while we have Earlybird open. The answer comes once it can be used.
    pub fn invite_guest(&self) -> async_channel::Receiver<Result<String>> {
        let (answer, result) = async_channel::bounded(1);
        self.send(Command::InviteGuest { answer });
        result
    }

    /// Uses such an invitation. The answer comes once we are let in, and says which channel to join.
    pub fn visit(&self, text: &str) -> async_channel::Receiver<Result<Visiting>> {
        let (answer, result) = async_channel::bounded(1);
        self.send(Command::Visit { text: text.to_owned(), answer });
        result
    }

    /// The channel we are a guest in, or may be.
    pub fn visiting(&self) -> Option<Visiting> {
        lock(&self.shared.guests).visiting().cloned()
    }

    fn end_visit(&self) {
        if let Some(visit) = lock(&self.shared.guests).visit.take() {
            self.send(Command::EndVisit(Box::new(visit)));
        }
    }

    /// What someone is called that we only know from a call with guests.
    pub fn guest_name(&self, key: &Key) -> Option<String> {
        lock(&self.shared.guests).name_of(key)
    }

    /// Who let this guest in. `None` for anyone who is not a guest of ours.
    pub fn let_in_by(&self, key: &Key) -> Option<Key> {
        lock(&self.shared.guests).guests.get(key).map(|guest| guest.pass.issuer)
    }

    pub fn may_put_out(&self, key: &Key) -> bool {
        let node = self.node();
        let board = lock(&self.shared.guests);
        let Some(pass) = board.guests.get(key).map(|guest| &guest.pass) else { return false };
        node.server(&pass.server).is_some_and(|state| state.may_put_out(&node.me(), pass, now_ms()))
    }

    /// Puts a guest out of the call. They cannot come back without a new invitation.
    pub fn put_out(&self, key: &Key) -> Result<()> {
        ensure!(self.may_put_out(key), "only whoever let them in, or someone who looks after people, can do that");
        let out = {
            let node = self.node();
            let pass = lock(&self.shared.guests).guests.get(key).map(|guest| guest.pass.clone());
            PutOut::new(pass.context("they have left")?, &node.secret_key())
        };
        self.send(Command::PutOut(Box::new(out)));
        Ok(())
    }

    /// Changes what others see us doing.
    pub fn set_status(&self, status: Status) {
        let status = status.tidy();
        if std::mem::replace(&mut lock(&self.shared.status).mine, status.clone()) != status {
            self.send(Command::Status);
        }
    }

    /// What someone says they are doing, ourselves included.
    pub fn status_of(&self, key: &Key) -> Status {
        // Not both locks at once.
        let me = self.node().me();
        let board = lock(&self.shared.status);
        if *key == me {
            return board.mine.clone();
        }
        board.others.get(key).map(|(status, _)| status.clone()).unwrap_or_default()
    }

    /// Plays a sound from the server's soundboard to everyone in our voice channel. `Update::Sound` comes for us too.
    pub fn play_sound(&self, sound: PictureId) -> Result<()> {
        let spot = self.voice().context("join a voice channel first")?;
        ensure!(voice::on_board(&self.node(), &spot.server, &sound), "that sound is not on this server");
        self.send(Command::Sound(sound));
        Ok(())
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
        let spot = VoiceSpot { server, channel, muted: false, deafened: false };
        members.retain(|m| guest::together(&node, &self.shared.guests, &spot, &m.key));
        members
    }

    /// Audio from the others in our voice channel: (who, number, packet).
    pub fn voice_heard(&self) -> async_channel::Receiver<(Key, u32, Vec<u8>)> {
        self.network.heard.clone()
    }

    /// Takes our own audio to the others in our voice channel.
    pub fn voice_said(&self) -> async_channel::Sender<Said> {
        self.network.said.clone()
    }

    /// How many in our voice channel have a connection too weak for our full voice. They get the light one.
    pub fn weak_lines(&self) -> usize {
        lock(&self.shared.voice).lines.values().filter(|line| line.weak).count()
    }

    /// Offers our screen to the voice channel we are in. `pictures`, of `bitrate` bits a second at most, go to whoever
    /// watches. `ask` is called when they need something else.
    pub fn start_sharing(
        &self,
        pictures: async_channel::Receiver<Arc<VideoFrame>>,
        bitrate: u32,
        ask: impl Fn(Ask) + Send + Sync + 'static,
    ) -> Result<()> {
        ensure!(self.voice().is_some(), "join a voice channel first");
        let mut id = [0; 4];
        getrandom::fill(&mut id).context("no random numbers")?;
        let share = u32::from_le_bytes(id);
        lock(&self.shared.screen).offer = Some(screen::Offer::new(share, bitrate, Arc::new(ask)));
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
        while self.network.share_heard.try_recv().is_ok() {}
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

    /// For whoever shows the screen we are watching to call when a picture was damaged: asks for one to start from again.
    pub fn picture_lost(&self) -> impl Fn() + Send + Sync + 'static {
        let shared = self.shared.clone();
        move || {
            if let Some(watching) = &mut lock(&shared.screen).watching {
                watching.lose();
            }
        }
    }

    /// Whose screen we are watching.
    pub fn watching(&self) -> Option<Key> {
        lock(&self.shared.screen).watching.as_ref().map(|watching| watching.from)
    }

    /// Sound from the screen we are watching: (number, packet).
    pub fn share_heard(&self) -> async_channel::Receiver<(u32, Vec<u8>)> {
        self.network.share_heard.clone()
    }

    /// Takes our shared screen's sound to those watching it: (number, packet).
    pub fn share_said(&self) -> async_channel::Sender<(u32, Vec<u8>)> {
        self.network.share_said.clone()
    }

    fn send(&self, command: Command) {
        // Only fails once the network has stopped, and then there is no one to tell.
        let _ = self.network.commands.try_send(command);
    }
}
