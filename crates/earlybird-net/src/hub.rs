//! Keeps one connection to each member who is online and passes events along.
//!
//! Lock order: `peers`, then `told`, then `node`, then `guests`. `voice` and `screen` are each
//! taken on their own or after `peers`, and so is `files`. None is held across an await.

mod calls;
mod file_mail;
mod files;
mod guests;
mod invites;
mod kept;
mod mail;
mod messages;
mod peers;
mod screens;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use earlybird_core::priority::{Punctual, ahead_of_others};
use earlybird_core::{EventId, Invite, Key, PictureId, SecretKey, ServerId};
use iroh::endpoint::{Connection, PortmapperConfig, QuicTransportConfig, RelayMode, VarInt, presets};
use iroh::{Endpoint, EndpointAddr};
use tokio::sync::Semaphore;

use crate::book::Book;
use crate::line::DATAGRAMS_WAITING;
use crate::mail::Mail;
use crate::outbox::Outbox;
use crate::pacing::Pacing;
use crate::voice::Datagram;
use crate::{AudioQueues, Command, Mailbox, Reach, Shared, Update, files as sharing, lock};

pub(crate) use mail::{MailBoard, Standing};

/// What copies speak with each other. Version 0.1.0 spoke `earlybird/1`, and cannot be talked to.
const ALPN: &[u8] = b"earlybird/2";
/// Bytes on their way on one stream, so that a file can fill a fast line to someone far away. On all of them there is room
/// for as many files as one person gets at once, and for the rest.
const STREAM_WINDOW: u32 = 16 * 1024 * 1024;
const WINDOW: u32 = STREAM_WINDOW * (MAX_FETCHING as u32 + 2);
/// Threads that everything goes through, except what waits for a disk.
const WORKERS: usize = 2;
const TICK: Duration = Duration::from_secs(1);
/// Most who are connecting to us at once, and how long they get for it.
const MAX_AT_THE_DOOR: usize = 256;
const GREETING: Duration = Duration::from_secs(30);
/// How often someone watching a screen says so, and how much has arrived.
const WATCH_TICK: Duration = Duration::from_millis(50);
/// How often to ask everyone again, in case something was missed.
const RESYNC_TICKS: u32 = 30;
/// How often to repeat our status.
const STATUS_TICKS: u32 = 5;
/// How often invites and our friend code are left again. The address book keeps them for days.
const INVITE_TICKS: u32 = 60 * 60;
const MAX_DIAL_WAIT: Duration = Duration::from_secs(60);
/// Most shared folders fetched at once.
const MAX_FETCHING: usize = 4;

struct Peer {
    frames: Outbox,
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
    /// Messages of theirs of which we have told them that we read them.
    told: BTreeSet<EventId>,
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
    /// Held during calls, and while files are on their way.
    punctual: Mutex<Option<Punctual>>,
    post: mail::Post,
    /// Something may have been shared, or taken back.
    news: AtomicBool,
    /// Whether the disk was too full to take anything in, when we last looked.
    full: AtomicBool,
    /// Whose events went over the limits since we started, so that it is said once.
    over: Mutex<BTreeSet<(ServerId, Key)>>,
}

pub(crate) fn run(
    shared: Arc<Shared>,
    reach: Reach,
    mailbox: Mailbox,
    commands: async_channel::Receiver<Command>,
    updates: async_channel::Sender<Update>,
    audio: AudioQueues,
    ready: std::sync::mpsc::Sender<Result<()>>,
) {
    let started = AtomicUsize::new(0);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKERS)
        .on_thread_start(move || {
            // The workers are the first to start. Those after them read and write files, and are in less of a hurry.
            if started.fetch_add(1, Ordering::Relaxed) < WORKERS {
                ahead_of_others();
            }
        })
        .enable_all()
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = ready.send(Err(error.into()));
            return;
        }
    };
    runtime.block_on(async move {
        let secret = lock(&shared.node).secret_key();
        let me = *secret.public().as_bytes();
        let mail = match Mail::new(&mailbox, secret.clone()) {
            Ok(mail) => mail,
            Err(error) => {
                let _ = ready.send(Err(error));
                return;
            }
        };
        let endpoint = match bind(secret, reach).await {
            Ok(endpoint) => endpoint,
            Err(error) => {
                let _ = ready.send(Err(error));
                return;
            }
        };
        let book = match reach {
            Reach::Internet => Book::public(&endpoint),
            _ => Ok(Book::folder()),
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
            punctual: Mutex::default(),
            post: mail::Post::new(mail),
            news: AtomicBool::new(true),
            full: AtomicBool::new(false),
            over: Mutex::default(),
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
        tokio::task::spawn_blocking({
            let shared = hub.shared.clone();
            move || shared.tidy_files()
        });
        tokio::spawn(hub.clone().mail_loop());
        hub.main_loop(commands).await;
    });
}

async fn bind(secret: SecretKey, reach: Reach) -> Result<Endpoint> {
    let local = |address: &str| {
        let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).clear_ip_transports();
        anyhow::Ok(builder.bind_addr(address)?.portmapper_config(PortmapperConfig::Disabled))
    };
    let builder = match reach {
        Reach::Internet => Endpoint::builder(presets::N0),
        Reach::ThisComputer => local("127.0.0.1:0")?,
        #[cfg(test)]
        Reach::OtherHome => local("[::1]:0")?,
    };
    let transport = QuicTransportConfig::builder()
        .stream_receive_window(VarInt::from_u32(STREAM_WINDOW))
        .receive_window(VarInt::from_u32(WINDOW))
        .send_window(STREAM_WINDOW.into())
        .datagram_send_buffer_size(DATAGRAMS_WAITING)
        .congestion_controller_factory(Arc::new(Pacing))
        .build();
    Ok(builder.secret_key(secret).alpns(vec![ALPN.to_vec()]).transport_config(transport).bind().await?)
}

impl Hub {
    async fn main_loop(self: Arc<Self>, commands: async_channel::Receiver<Command>) {
        let accept = tokio::spawn({
            let hub = self.clone();
            async move {
                let door = Arc::new(Semaphore::new(MAX_AT_THE_DOOR));
                while let Some(incoming) = hub.endpoint.accept().await {
                    let Ok(place) = door.clone().try_acquire_owned() else {
                        incoming.refuse();
                        continue;
                    };
                    let hub = hub.clone();
                    tokio::spawn(async move {
                        // Whoever does not say anything soon is not one of us.
                        let greeted = tokio::time::timeout(GREETING, async {
                            let connection = incoming.accept()?.await?;
                            let streams = connection.accept_bi().await?;
                            anyhow::Ok((connection, streams))
                        });
                        let greeted = greeted.await;
                        drop(place);
                        if let Ok(Ok((connection, streams))) = greeted {
                            hub.serve(connection, streams, false).await;
                        }
                    });
                }
            }
        });
        let leaving = tokio::spawn(self.clone().file_loop());
        let mut tick = tokio::time::interval(TICK);
        let mut ticks = 0u32;
        let mut watch_tick = tokio::time::interval(WATCH_TICK);
        loop {
            tokio::select! {
                _ = watch_tick.tick() => {
                    self.send_watch();
                    self.adapt_screen();
                }
                command = commands.recv() => match command {
                    Ok(Command::Publish { server, events }) => {
                        self.publish(server, &events, None);
                        self.tend();
                        self.count_unleft();
                        self.mind_mail();
                    }
                    Ok(Command::Letters) => {
                        self.deliver();
                        self.mind_mail();
                    }
                    Ok(Command::Reads) => self.tell_reads(),
                    Ok(Command::Resync) => {
                        lock(&self.dials).values_mut().for_each(|d| d.not_before = None);
                        self.hello_all();
                        self.dial_missing();
                    }
                    Ok(Command::Voice) => {
                        self.be_punctual();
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
                    Ok(Command::LeaveInvite { server, answer }) => reply(answer, self.clone().leave_invite(server)),
                    Ok(Command::ReadInvite { text, answer }) => reply(answer, self.clone().read_invite(text)),
                    Ok(Command::FriendCode { fresh, answer }) => reply(answer, self.clone().friend_code(fresh)),
                    Ok(Command::AskFriend { text, words, answer }) => {
                        reply(answer, self.clone().ask_friend(text, words));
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
                    Ok(Command::Look) => self.note_news(),
                    Ok(Command::Save { id, folder, answer }) => reply(answer, self.clone().save(id, folder)),
                    Ok(Command::ClearParts { what, into, busy }) => {
                        tokio::spawn(async move {
                            let _still = busy.lock().await;
                            let _ = tokio::task::spawn_blocking(move || sharing::clear_parts(&what, &into)).await;
                        });
                    }
                    Ok(Command::InviteGuest { answer }) => reply(answer, self.clone().invite_guest()),
                    Ok(Command::Visit { text, answer }) => reply(answer, self.clone().visit(text)),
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
                    self.mind_files();
                    self.fetch_files();
                    self.be_punctual();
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
                    self.look_at_disk();
                    if ticks.is_multiple_of(RESYNC_TICKS) {
                        self.hello_all();
                        // For those who had no room for all of it.
                        self.deliver();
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
        // It goes on where it stopped.
        leaving.abort();
        self.last_mail().await;
        let _ = tokio::time::timeout(Duration::from_secs(2), self.endpoint.close()).await;
    }

    /// Says so when the disk is too full to take anything in, and asks for what was missed once it is not.
    fn look_at_disk(&self) {
        let full = lock(&self.shared.node).is_full();
        if self.full.swap(full, Ordering::Relaxed) != full {
            let _ = self.updates.try_send(Update::DiskFull(full));
            if !full {
                self.hello_all();
            }
        }
    }

    fn address(&self) -> EndpointAddr {
        match self.reach {
            Reach::Internet => self.endpoint.addr(),
            _ => self
                .endpoint
                .bound_sockets()
                .into_iter()
                .fold(EndpointAddr::new(self.endpoint.id()), EndpointAddr::with_ip_addr),
        }
    }

    fn changed(&self) {
        self.note_news();
        let _ = self.updates.try_send(Update::Changed);
    }

    /// Has waits end on time while there is something to be in time for. It takes a little power, so not otherwise.
    fn be_punctual(&self) {
        let in_call = lock(&self.shared.voice).mine.is_some();
        let busy = in_call || lock(&self.shared.files).busy();
        let mut punctual = lock(&self.punctual);
        if busy != punctual.is_some() {
            *punctual = busy.then(Punctual::new);
        }
    }
}

/// Answers something that takes a while, without keeping everyone else waiting.
fn reply<T: Send + 'static>(answer: async_channel::Sender<T>, work: impl Future<Output = T> + Send + 'static) {
    tokio::spawn(async move {
        let _ = answer.try_send(work.await);
    });
}

/// An address is only believed if it is for the key it is filed under.
fn parse_address(bytes: &[u8], key: &Key) -> Option<EndpointAddr> {
    postcard::from_bytes::<EndpointAddr>(bytes).ok().filter(|a| a.id.as_bytes() == key)
}
