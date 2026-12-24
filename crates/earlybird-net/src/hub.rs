//! Keeps one connection to each member who is online and passes events along.
//!
//! Lock order: `peers`, then `told`, then `node`, then `guests`. `voice` and `screen` are each
//! taken on their own or after `peers`, and so is `files`. None is held across an await.

mod guests;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bytes::Bytes;
use earlybird_core::{
    Checked, CheckedLetters, EventId, FriendCard, FriendCode, Invite, Key, LeftInvite, Node, PictureId, SecretKey,
    ServerId, ShareId, SignedEvent, Ticket, TicketKind, VideoFrame,
};
use iroh::endpoint::{
    Connection, PathList, PortmapperConfig, QuicTransportConfig, RecvStream, RelayMode, SendStream, VarInt, presets,
};
use iroh::{Endpoint, EndpointAddr, PublicKey};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

use crate::book::Book;
use crate::files::{self, DownloadState, Stopped};
use crate::guest::together;
use crate::line::DATAGRAMS_WAITING;
use crate::screen::{Listing, Watcher, read_header, read_picture, write_pictures};
use crate::voice::{
    Datagram, PRESENCE_LIFETIME, Presence, STATUS_LIFETIME, VoiceBoard, VoiceSpot, both_members, on_board,
};
use crate::wire::{Frame, Want, read_frame, write_frame};
use crate::{AudioQueues, Command, INVITE_LIFETIME_MS, InviteCode, Reach, Said, Shared, Update, lock, picture};

/// What copies speak with each other. Version 0.1.0 spoke `earlybird/1`, and cannot be talked to.
const ALPN: &[u8] = b"earlybird/2";
/// Bytes on their way on one stream.
const STREAM_WINDOW: VarInt = VarInt::from_u32(4 * 1024 * 1024);
const TICK: Duration = Duration::from_secs(1);
/// How often someone watching a screen says so, and how much has arrived.
const WATCH_TICK: Duration = Duration::from_millis(100);
/// How often to ask everyone again, in case something was missed.
const RESYNC_TICKS: u32 = 30;
/// How often to repeat our status.
const STATUS_TICKS: u32 = 5;
/// How often invites and our friend code are left again. The address book keeps them for days.
const INVITE_TICKS: u32 = 60 * 60;
const BOOK_TIMEOUT: Duration = Duration::from_secs(15);
const DIAL_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_DIAL_WAIT: Duration = Duration::from_secs(60);
const BATCH_BYTES: usize = 512 * 1024;
/// Most shared folders sent to one person at once, and fetched in all.
const MAX_SENDING: usize = 4;
const MAX_FETCHING: usize = 4;
/// Most pictures fetched at once.
const MAX_FETCHES: usize = 3;

struct Peer {
    frames: mpsc::UnboundedSender<Frame>,
    connection: Connection,
    dialer: Key,
    since: Instant,
    serial: u64,
    /// Invites they showed us, by server.
    invites: BTreeMap<ServerId, Invite>,
    /// Servers we have asked them about.
    asked: BTreeSet<ServerId>,
    /// Letters we have handed them.
    sent: BTreeSet<EventId>,
}

/// Something tried again after a while, longer after each failure.
#[derive(Default)]
struct Dial {
    busy: bool,
    failures: u32,
    not_before: Option<Instant>,
}

impl Dial {
    fn is_due(&self) -> bool {
        !self.busy && self.not_before.is_none_or(|at| Instant::now() >= at)
    }

    fn failed(&mut self) {
        self.busy = false;
        self.failures += 1;
        let wait = Duration::from_secs(1 << self.failures.min(6)).min(MAX_DIAL_WAIT);
        self.not_before = Some(Instant::now() + wait);
    }
}

/// Two connections made within this long of each other were made at once, by both sides.
const AT_ONCE: Duration = Duration::from_secs(3);

/// Nobody gets to play sounds faster than this.
const SOUNDS_APART: Duration = Duration::from_millis(400);

struct Hub {
    shared: Arc<Shared>,
    endpoint: Endpoint,
    book: Book,
    reach: Reach,
    me: Key,
    updates: async_channel::Sender<Update>,
    peers: Mutex<HashMap<Key, Peer>>,
    dials: Mutex<HashMap<Key, Dial>>,
    /// Pictures we have asked for.
    fetches: Mutex<HashMap<PictureId, Dial>>,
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
        let book = match reach {
            Reach::Internet => Book::public(&endpoint),
            Reach::ThisComputer => Ok(Book::folder()),
        };
        let book = match book {
            Ok(book) => book,
            Err(error) => {
                let _ = ready.send(Err(error));
                return;
            }
        };
        let hub = Arc::new(Hub {
            shared,
            endpoint,
            book,
            reach,
            me,
            updates,
            peers: Mutex::default(),
            dials: Mutex::default(),
            fetches: Mutex::default(),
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
                while let Ok(said) = said.recv().await {
                    hub.send_audio(said);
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
    // So that a shared folder can fill a fast line to someone far away.
    let transport = QuicTransportConfig::builder()
        .stream_receive_window(STREAM_WINDOW)
        .datagram_send_buffer_size(DATAGRAMS_WAITING)
        .build();
    Ok(builder.secret_key(secret).alpns(vec![ALPN.to_vec()]).transport_config(transport).bind().await?)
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
                    Ok(Command::Publish { server, events }) => {
                        self.publish(server, &events, None);
                        self.tend();
                    }
                    Ok(Command::Letters) => self.deliver(),
                    Ok(Command::Resync) => {
                        lock(&self.dials).values_mut().for_each(|d| d.not_before = None);
                        self.hello_all();
                        self.dial_missing();
                    }
                    Ok(Command::Voice) => {
                        self.announce();
                        self.changed();
                    }
                    Ok(Command::Status) => {
                        self.tell_status();
                        self.changed();
                    }
                    Ok(Command::Sound(sound)) => {
                        tokio::spawn(self.clone().send_sound(sound));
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
                    Ok(Command::LeaveInvite { server, answer }) => {
                        let hub = self.clone();
                        tokio::spawn(async move {
                            let _ = answer.try_send(hub.leave_invite(server).await);
                        });
                    }
                    Ok(Command::ReadInvite { text, answer }) => {
                        let hub = self.clone();
                        tokio::spawn(async move {
                            let _ = answer.try_send(hub.read_invite(text).await);
                        });
                    }
                    Ok(Command::FriendCode { fresh, answer }) => {
                        let hub = self.clone();
                        tokio::spawn(async move {
                            let _ = answer.try_send(hub.friend_code(fresh).await);
                        });
                    }
                    Ok(Command::AskFriend { text, words, answer }) => {
                        let hub = self.clone();
                        tokio::spawn(async move {
                            let _ = answer.try_send(hub.ask_friend(text, &words).await);
                        });
                    }
                    Ok(Command::Friend(key)) => self.settle_with(key),
                    Ok(Command::Looks) => {
                        let friends: Vec<Key> = lock(&self.shared.node).friends().map(|friend| friend.key).collect();
                        friends.iter().for_each(|key| self.tell_friend(key));
                        tokio::spawn(self.clone().leave_card_again());
                    }
                    Ok(Command::Files) => {
                        self.fetch_files();
                        let _ = self.updates.try_send(Update::Files);
                    }
                    Ok(Command::ClearParts { what, into, busy }) => {
                        tokio::spawn(async move {
                            let _still = busy.lock().await;
                            let _ = tokio::task::spawn_blocking(move || files::clear_parts(&what, &into)).await;
                        });
                    }
                    Ok(Command::InviteGuest { answer }) => {
                        let hub = self.clone();
                        tokio::spawn(async move {
                            let _ = answer.try_send(hub.invite_guest().await);
                        });
                    }
                    Ok(Command::Visit { text, answer }) => {
                        let hub = self.clone();
                        tokio::spawn(async move {
                            let _ = answer.try_send(hub.visit(text).await);
                        });
                    }
                    Ok(Command::EndVisit(visit)) => self.part_from(Some(*visit)),
                    Ok(Command::PutOut(out)) => self.put_out(*out),
                    Ok(Command::Stop) | Err(_) => break,
                },
                _ = tick.tick() => {
                    *lock(&self.shared.address) = Some(self.address());
                    self.dial_missing();
                    self.fetch_pictures();
                    self.check_voice();
                    self.tend();
                    self.fetch_files();
                    if lock(&self.shared.files).count() {
                        let _ = self.updates.try_send(Update::Files);
                    }
                    if ticks.is_multiple_of(INVITE_TICKS) {
                        tokio::spawn(self.clone().leave_invites_again());
                    }
                    ticks = ticks.wrapping_add(1);
                    if ticks.is_multiple_of(STATUS_TICKS) {
                        self.tell_status();
                        self.forget_statuses();
                    }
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

    /// Leaves a short invite, or the one we left not long ago.
    async fn leave_invite(&self, server: ServerId) -> Result<String> {
        let recent = lock(&self.shared.node).recent_invite(&server);
        let left = match recent {
            Some(left) => left,
            None => {
                let invite = lock(&self.shared.node).invite(server, INVITE_LIFETIME_MS)?;
                let ticket = tokio::task::spawn_blocking(|| Ticket::new(TicketKind::Invite)).await??;
                let left = LeftInvite {
                    text: ticket.text(),
                    server,
                    issued_ms: invite.issued_ms,
                    expires_ms: invite.expires_ms,
                    secret: ticket.secret().to_bytes(),
                    note: ticket.seal(&invite)?,
                };
                lock(&self.shared.node).add_left_invite(left.clone())?;
                left
            }
        };
        self.leave(&left).await?;
        Ok(left.text)
    }

    async fn leave(&self, left: &LeftInvite) -> Result<()> {
        self.leave_note(&SecretKey::from_bytes(&left.secret), &left.note).await
    }

    async fn leave_note(&self, secret: &SecretKey, note: &str) -> Result<()> {
        let address = self.address();
        let left = self.book.leave(secret, note, &address);
        tokio::time::timeout(BOOK_TIMEOUT, left).await.context("the address book did not answer, are you online?")?
    }

    /// Leaves our friend code, with the name we go by now.
    async fn friend_code(&self, fresh: bool) -> Result<String> {
        let old = lock(&self.shared.node).friend_code();
        let (old, new) = tokio::task::spawn_blocking(move || {
            let old = old.map(|code| Ticket::parse(TicketKind::Friend, &code.text)).transpose()?;
            let new = (fresh || old.is_none()).then(|| Ticket::new(TicketKind::Friend)).transpose()?;
            anyhow::Ok((old, new))
        })
        .await??;
        if let Some(new) = &new {
            lock(&self.shared.node).set_friend_code(&FriendCode { text: new.text(), proof: new.proof() })?;
            // Nothing that anyone can open.
            if let Some(old) = &old
                && let Err(error) = self.leave_note(old.secret(), "-").await
            {
                tracing::debug!("the old friend code could not be taken away: {error:#}");
            }
        }
        let ticket = new.or(old).context("no friend code")?;
        let name = lock(&self.shared.node).display_name().context("choose your name first")?;
        self.leave_note(ticket.secret(), &ticket.seal_card(&FriendCard::new(self.me, &name))?).await?;
        Ok(ticket.text())
    }

    /// If we have ever given out a friend code.
    async fn leave_card_again(self: Arc<Self>) {
        if lock(&self.shared.node).friend_code().is_none() {
            return;
        }
        if let Err(error) = self.friend_code(false).await {
            tracing::debug!("the friend code could not be left again: {error:#}");
        }
    }

    async fn ask_friend(self: Arc<Self>, text: String, words: &str) -> Result<Key> {
        let ticket = tokio::task::spawn_blocking(move || Ticket::parse(TicketKind::Friend, &text)).await??;
        let (note, address) =
            self.read_note(&ticket).await?.context("nobody has that friend code. Check each letter, or ask again")?;
        let FriendCard { key, name } = ticket.open_card(&note)?;
        {
            let mut node = lock(&self.shared.node);
            node.ask_friend(key, &name, Some(ticket.proof()), words)?;
            if let Some(address) = address {
                node.set_peer_hint(&key, &postcard::to_stdvec(&address)?)?;
            }
        }
        // There may be an attempt under way to where they were before.
        if !lock(&self.peers).contains_key(&key) {
            lock(&self.dials).entry(key).or_default().busy = true;
            tokio::spawn(self.clone().dial(key));
        }
        self.settle_with(key);
        Ok(key)
    }

    /// Tells someone how things stand with them, now or once we meet.
    fn settle_with(self: &Arc<Self>, key: Key) {
        self.tell_friend(&key);
        // As a friend they may have things for us, and we for them.
        self.hello(key);
        self.deliver();
        if let Some(dial) = lock(&self.dials).get_mut(&key) {
            dial.not_before = None;
        }
        self.dial_missing();
        self.changed();
    }

    fn tell_friend(&self, key: &Key) {
        let peers = lock(&self.peers);
        let Some(peer) = peers.get(key) else { return };
        if let Some(said) = lock(&self.shared.node).friend_news_for(key) {
            let _ = peer.frames.send(Frame::Friend(said));
        }
    }

    /// Now and then, as the address book forgets.
    async fn leave_invites_again(self: Arc<Self>) {
        let all = lock(&self.shared.node).left_invites();
        for left in all {
            if let Err(error) = self.leave(&left).await {
                tracing::debug!("an invite could not be left again: {error:#}");
            }
        }
        self.leave_card_again().await;
    }

    async fn read_note(&self, ticket: &Ticket) -> Result<Option<(String, Option<EndpointAddr>)>> {
        let read = self.book.read(ticket.secret().public());
        tokio::time::timeout(BOOK_TIMEOUT, read).await.context("the address book did not answer, are you online?")?
    }

    async fn read_invite(&self, text: String) -> Result<InviteCode> {
        let ticket = tokio::task::spawn_blocking(move || Ticket::parse(TicketKind::Invite, &text)).await??;
        let missing = "no such invite. Check each letter, or ask for a new one: they last 7 days";
        let (note, address) = self.read_note(&ticket).await?.context(missing)?;
        let invite = ticket.open(&note)?;
        let address = address.map_or_else(|| PublicKey::from_bytes(&invite.issuer).map(EndpointAddr::new), Ok)?;
        Ok(InviteCode { invite, address })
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

    async fn dial(self: Arc<Self>, key: Key) {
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
        if let Some(connection) = connection {
            self.serve(connection, true).await;
        }
    }

    /// Asks for the pictures we lack, of those who are online and may have them.
    fn fetch_pictures(self: &Arc<Self>) {
        let missing = lock(&self.shared.node).missing_pictures();
        let mut fetches = lock(&self.fetches);
        fetches.retain(|id, fetch| fetch.busy || missing.iter().any(|(wanted, _)| wanted == id));
        let mut busy = fetches.values().filter(|fetch| fetch.busy).count();
        for (id, holders) in missing {
            let peers: Vec<Connection> = {
                let peers = lock(&self.peers);
                holders.iter().filter_map(|key| Some(peers.get(key)?.connection.clone())).collect()
            };
            let fetch = fetches.entry(id).or_default();
            if busy >= MAX_FETCHES || peers.is_empty() || !fetch.is_due() {
                continue;
            }
            // Whose it is first, then the others in turn.
            let connection = peers[fetch.failures as usize % peers.len()].clone();
            fetch.busy = true;
            busy += 1;
            tokio::spawn(self.clone().fetch_picture(id, connection));
        }
    }

    async fn fetch_picture(self: Arc<Self>, id: PictureId, connection: Connection) {
        let result = picture::fetch(connection, id).await;
        let result = result.and_then(|data| lock(&self.shared.node).add_picture(&data));
        if let Err(error) = &result {
            tracing::debug!("a picture did not arrive: {error:#}");
            lock(&self.fetches).entry(id).or_default().failed();
        } else {
            lock(&self.fetches).remove(&id);
            self.changed();
        }
    }

    /// Starts the downloads that wait for someone who is here now.
    fn fetch_files(self: &Arc<Self>) {
        let peers = lock(&self.peers);
        let mut board = lock(&self.shared.files);
        let mut running = board.fetches.values().filter(|fetch| fetch.run.is_some()).count();
        let due: Vec<_> =
            board.fetches.iter().filter(|(_, f)| f.is_due()).map(|(id, f)| (*id, f.download.from)).collect();
        for (id, from) in due {
            let Some(peer) = peers.get(&from).filter(|_| running < MAX_FETCHING) else { continue };
            running += 1;
            board.runs += 1;
            let number = board.runs;
            let run = tokio::spawn(self.clone().fetch_one(id, number, peer.connection.clone()));
            if let Some(fetch) = board.fetches.get_mut(&id) {
                fetch.run = Some((number, run.abort_handle()));
            }
        }
    }

    async fn fetch_one(self: Arc<Self>, id: ShareId, number: u64, connection: Connection) {
        // Unless it was stopped in the meantime.
        let mine = |fetch: &&mut files::Fetch| fetch.run.as_ref().is_some_and(|(run, _)| *run == number);
        let job = lock(&self.shared.files).fetches.get_mut(&id).filter(mine).map(|fetch| fetch.job());
        let Some(job) = job else { return };
        let keep = |contents: &Arc<earlybird_core::share::Contents>| {
            if let Some(fetch) = lock(&self.shared.files).fetches.get_mut(&id) {
                fetch.contents = Some(contents.clone());
            }
        };
        let result = files::fetch(connection, job, keep).await;
        {
            let mut board = lock(&self.shared.files);
            let Some(fetch) = board.fetches.get_mut(&id).filter(mine) else { return };
            fetch.stop();
            match result {
                Ok(missed) => {
                    (fetch.download.state, fetch.download.missed) = (DownloadState::Done, missed);
                    fetch.contents = None;
                }
                Err(Stopped::Failed(why)) => fetch.download.state = DownloadState::Failed(why),
                Err(Stopped::Lost(error)) => {
                    tracing::debug!("a download stopped: {error:#}");
                    fetch.failures += 1;
                    let wait = Duration::from_secs(1 << fetch.failures.min(5));
                    fetch.not_before = Some(Instant::now() + wait);
                }
            }
        }
        if let Err(error) = self.shared.save_downloads() {
            tracing::warn!("cannot note down a download: {error:#}");
        }
        let _ = self.updates.try_send(Update::Files);
    }

    /// Answers someone who asks for a folder or file we share.
    async fn send_files(
        self: Arc<Self>,
        to: Key,
        connection: Connection,
        send: SendStream,
        mut recv: RecvStream,
        _permit: OwnedSemaphorePermit,
    ) {
        let Ok(id) = picture::read_request(&mut recv).await else { return };
        let _sending = Sending::new(&self.shared, id, to);
        let root = || lock(&self.shared.node).share_for(&to, &id);
        let list = || lock(&self.shared.node).share_contents(&id);
        let in_call = || {
            let voice = lock(&self.shared.voice);
            voice.mine.is_some() || voice.others.contains_key(&to)
        };
        if let Err(error) = files::serve(&connection, send, &mut recv, root, list, in_call).await {
            tracing::debug!("stopped sending a share: {error:#}");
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
        let pictures = tokio::spawn({
            let (hub, connection) = (self.clone(), connection.clone());
            async move {
                let shares = Arc::new(Semaphore::new(MAX_SENDING));
                // One at a time, so nobody can make us read out many at once.
                while let Ok((send, mut recv)) = connection.accept_bi().await {
                    let Ok(id) = picture::read_request(&mut recv).await else { continue };
                    if id == files::FILES {
                        if let Ok(permit) = shares.clone().try_acquire_owned() {
                            tokio::spawn(hub.clone().send_files(key, connection.clone(), send, recv, permit));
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
    fn register(
        &self,
        key: Key,
        frames: mpsc::UnboundedSender<Frame>,
        connection: Connection,
        dialer: Key,
    ) -> Option<u64> {
        let mut peers = lock(&self.peers);
        if let Some(old) = peers.get(&key) {
            let at_once = old.dialer != dialer && old.since.elapsed() < AT_ONCE;
            if at_once && old.dialer == self.me.min(key) && old.connection.close_reason().is_none() {
                return None;
            }
            old.connection.close(0u32.into(), b"replaced");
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
        };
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
            // They show their pass again if they come back.
            lock(&self.shared.guests).guests.remove(&key);
            lock(&self.shared.status).others.remove(&key);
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
        if node.contacts().contains(&key) {
            let _ = peer.frames.send(Frame::Talks(node.talk_counts(&key)));
        }
    }

    fn handle(self: &Arc<Self>, from: Key, frame: Frame) -> Result<()> {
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
                    let _ = peer.frames.send(Frame::Got(got));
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
                    let _ = peer.frames.send(Frame::Friend(reply));
                }
                if friends {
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
        }
    }

    /// Lets people into private channels, or puts them out, where their roles have changed or run out.
    fn tend(&self) {
        match lock(&self.shared.node).tend_channels() {
            Ok(false) => return,
            Ok(true) => {}
            Err(error) => tracing::warn!("cannot tend the private channels: {error:#}"),
        }
        self.deliver();
        self.changed();
    }

    /// Hands everyone connected the letters we have for them, and those they can hold for people who are away.
    fn deliver(&self) {
        let mut peers = lock(&self.peers);
        let online: BTreeSet<Key> = peers.keys().copied().collect();
        let node = lock(&self.shared.node);
        for (key, peer) in peers.iter_mut() {
            let (mut batch, mut size) = (Vec::new(), 0);
            for (id, letter) in node.letters_for(key, &online, &peer.sent) {
                peer.sent.insert(id);
                size += letter.event.bytes.len() + letter.to.len() * 32 + 100;
                batch.push(letter);
                if size >= BATCH_BYTES {
                    let _ = peer.frames.send(Frame::Letters(std::mem::take(&mut batch)));
                    size = 0;
                }
            }
            if !batch.is_empty() {
                let _ = peer.frames.send(Frame::Letters(batch));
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
                    if node.heard_count(&want.server, &want.have)? {
                        self.changed();
                    }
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
                peers.keys().filter(|key| together(&node, &self.shared.guests, &spot, key)).copied().collect()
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
            && !{
                let node = lock(&self.shared.node);
                // Whoever is in a channel for an event may stay when that is over, but not once it is removed.
                let there = node.server(&spot.server).is_some_and(|s| s.channel(&spot.channel).is_some());
                let visiting = lock(&self.shared.guests)
                    .visiting()
                    .is_some_and(|place| (place.server, place.channel) == (spot.server, spot.channel));
                there && both_members(&node, &spot.server, &self.me) || visiting
            }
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
        self.check_guests();
        self.check_lines();
        self.check_screens();
        self.announce();
    }

    /// Once a second: how well our voice gets to those who hear it.
    fn check_lines(&self) {
        let peers = lock(&self.peers);
        let mut voice = lock(&self.shared.voice);
        let VoiceBoard { mine, others, lines, .. } = &mut *voice;
        let listens = |key: &Key| {
            mine.as_ref().is_some_and(|mine| others.get(key).is_some_and(|other| other.spot.same_channel(mine)))
        };
        lines.retain(|key, _| listens(key));
        for (key, peer) in peers.iter().filter(|(key, _)| listens(key)) {
            let stats = peer.connection.stats();
            let waiting = DATAGRAMS_WAITING.saturating_sub(peer.connection.datagram_send_buffer_space());
            lines.entry(*key).or_default().judge((stats.sent_packets, stats.lost_packets), waiting);
        }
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
            offer.adapt(|key| {
                let paths = peers.get(key).map(|peer| peer.connection.paths());
                let in_use = |paths: PathList<'_>| paths.iter().find(|path| path.is_selected()).map(|path| path.rtt());
                paths.and_then(in_use).unwrap_or_default()
            });
        }
        if changed {
            self.changed();
        }
    }

    fn on_datagram(&self, from: Key, bytes: &[u8]) {
        let Ok(datagram) = postcard::from_bytes::<Datagram>(bytes) else { return };
        match datagram {
            Datagram::Here(spot) => {
                if !together(&lock(&self.shared.node), &self.shared.guests, &spot, &from) {
                    return;
                }
                let presence = Presence { spot, heard: Instant::now() };
                let (before, mine) = {
                    let mut voice = lock(&self.shared.voice);
                    (voice.others.insert(from, presence), voice.mine)
                };
                if before.as_ref().is_none_or(|p| p.spot != spot) {
                    self.changed();
                }
                if before.is_none_or(|p| !p.spot.same_channel(&spot)) && mine.is_some_and(|m| m.same_channel(&spot)) {
                    self.pass_on_put_out(&from);
                }
            }
            Datagram::Gone => {
                if lock(&self.shared.voice).others.remove(&from).is_some() {
                    self.changed();
                }
            }
            Datagram::Audio { channel, number, packet } => {
                let Some(spot) = self.listening_to(&from, channel) else { return };
                if together(&lock(&self.shared.node), &self.shared.guests, &spot, &from) {
                    let _ = self.heard.try_send((from, number, packet));
                }
            }
            Datagram::Status(status) => {
                if !lock(&self.shared.node).people().contains(&from) {
                    return;
                }
                let status = status.tidy();
                let before = lock(&self.shared.status).others.insert(from, (status.clone(), Instant::now()));
                if before.map(|(status, _)| status).unwrap_or_default() != status {
                    self.changed();
                }
            }
            Datagram::Sound { channel, sound, number } => {
                let Some(spot) = self.listening_to(&from, channel) else { return };
                let node = lock(&self.shared.node);
                if together(&node, &self.shared.guests, &spot, &from) && on_board(&node, &spot.server, &sound) {
                    drop(node);
                    self.play_sound(from, sound, number);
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

    /// Someone wants our screen, or says how it is arriving. Only those in our voice channel get it.
    fn on_watch(&self, from: Key, share: u32, arrived: u32, key_wanted: bool) {
        let spot = {
            let voice = lock(&self.shared.voice);
            let Some(mine) = voice.mine else { return };
            if !voice.others.get(&from).is_some_and(|p| p.spot.same_channel(&mine)) {
                return;
            }
            mine
        };
        if !together(&lock(&self.shared.node), &self.shared.guests, &spot, &from) {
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

    /// Tells everyone connected what we are doing. Those who come later hear it the next time.
    fn tell_status(&self) {
        let status = encode(&Datagram::Status(lock(&self.shared.status).mine.clone()));
        let peers = lock(&self.peers);
        let known = lock(&self.shared.node).people();
        for (_, peer) in peers.iter().filter(|(key, _)| known.contains(*key)) {
            let _ = peer.connection.send_datagram(status.clone());
        }
    }

    fn forget_statuses(&self) {
        let mut board = lock(&self.shared.status);
        let before = board.others.len();
        board.others.retain(|_, (_, heard)| heard.elapsed() < STATUS_LIFETIME);
        let changed = board.others.len() != before;
        drop(board);
        if changed {
            self.changed();
        }
    }

    /// Has a soundboard sound played here, unless it is one we were already told of or too soon after their last.
    fn play_sound(&self, from: Key, sound: PictureId, number: u32) -> bool {
        let last = &mut lock(&self.shared.voice).sounds;
        if last.get(&from).is_some_and(|(before, at)| *before == number || at.elapsed() < SOUNDS_APART) {
            return false;
        }
        last.insert(from, (number, Instant::now()));
        let _ = self.updates.try_send(Update::Sound(sound));
        true
    }

    /// Plays a soundboard sound to our channel, ourselves included.
    async fn send_sound(self: Arc<Self>, sound: PictureId) {
        let mut number = [0; 4];
        let Some(spot) = lock(&self.shared.voice).mine else { return };
        if getrandom::fill(&mut number).is_err() {
            return;
        }
        let number = u32::from_le_bytes(number);
        if !self.play_sound(self.me, sound, number) {
            return;
        }
        let datagram = Datagram::Sound { channel: spot.tag(), sound, number };
        for _ in 0..3 {
            self.tell_voice(&datagram);
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }

    /// Sends our audio to everyone in the same channel who can hear.
    fn send_audio(&self, (number, packet, light): Said) {
        let (spot, listeners) = {
            let voice = lock(&self.shared.voice);
            let Some(mine) = voice.mine else { return };
            let weak = |key| voice.lines.get(key).is_some_and(|line| line.weak);
            let listeners: Vec<(Key, bool)> = voice
                .others
                .iter()
                .filter(|(_, p)| p.spot.same_channel(&mine) && !p.spot.deafened)
                .map(|(key, _)| (*key, weak(key)))
                .collect();
            (mine, listeners)
        };
        let ready = |packet| encode(&Datagram::Audio { channel: spot.tag(), number, packet });
        let light = light.map(ready);
        let full = ready(packet);
        let peers = lock(&self.peers);
        let node = lock(&self.shared.node);
        for (key, weak) in listeners {
            if together(&node, &self.shared.guests, &spot, &key)
                && let Some(peer) = peers.get(&key)
            {
                // Lost audio is filled in at the other end.
                let datagram = if weak { light.as_ref().unwrap_or(&full) } else { &full };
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
                .filter(|e| e.verify().is_ok_and(|b| b.action.removal().is_some_and(|removal| removal.member == *key)))
                .cloned()
                .collect();
            if !removal.is_empty() {
                send_events(&peer.frames, server, removal);
            }
        }
    }
}

/// Notes that someone is fetching something from us, for as long as it is kept.
struct Sending {
    shared: Arc<Shared>,
    what: (ShareId, Key),
}

impl Sending {
    fn new(shared: &Arc<Shared>, id: ShareId, to: Key) -> Self {
        lock(&shared.files).sending.push((id, to));
        Self { shared: shared.clone(), what: (id, to) }
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        let sending = &mut lock(&self.shared.files).sending;
        if let Some(at) = sending.iter().position(|one| *one == self.what) {
            sending.swap_remove(at);
        }
    }
}

fn encode(datagram: &Datagram) -> Bytes {
    postcard::to_stdvec(datagram).map(Bytes::from).unwrap_or_default()
}

fn size_of(events: &[SignedEvent]) -> usize {
    events.iter().map(|e| e.bytes.len() + e.sig.len()).sum()
}

/// Sends events in batches. Only the last is smaller than `BATCH_BYTES`, and it
/// is sent even when empty: it tells someone joining that they now have
/// everything.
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
