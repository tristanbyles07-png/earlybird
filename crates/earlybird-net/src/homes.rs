//! Copies with lines between them like those between homes: so many bits a second each way, some time to get there, and
//! a router that lets packets queue up. Shows how files, calls and screens get along on them.

use std::net::{SocketAddr, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, sleep, spawn};
use std::time::{Duration, Instant};

use earlybird_core::share::gather;
use earlybird_core::{ChannelKind, EventId, ServerId, Shared, VideoFrame};
use iroh::EndpointAddr;
use tempfile::TempDir;

use crate::{Ask, Client, InviteCode, Reach, lock};

/// One direction of a line.
#[derive(Clone, Copy)]
struct Way {
    /// Bits a second.
    speed: f64,
    /// How long a packet takes with none in front of it.
    delay: Duration,
    /// How long the router lets packets wait. Those that would wait longer are dropped.
    queue: Duration,
    /// The part of the packets that is lost for no reason, as on a poor wireless network.
    loss: f64,
}

const fn way(megabits: f64, delay_ms: u64, queue_ms: u64, loss: f64) -> Way {
    let (delay, queue) = (Duration::from_millis(delay_ms), Duration::from_millis(queue_ms));
    Way { speed: megabits * 1e6, delay, queue, loss }
}

/// One direction of Ada's line, with the queue that everyone's packets share.
struct Road {
    way: Way,
    /// When the last packet in the queue will have left it.
    free: Mutex<Instant>,
    /// How long each packet queued, in milliseconds.
    queued: Mutex<Vec<f32>>,
}

impl Road {
    fn new(way: Way) -> Arc<Self> {
        Arc::new(Self { way, free: Mutex::new(Instant::now()), queued: Mutex::default() })
    }

    /// When a packet of this size will get there. It does not if there is no room, or as `chance` has it, from 0 to 1.
    fn take(&self, size: usize, chance: f64) -> Option<Instant> {
        let mut free = lock(&self.free);
        let now = Instant::now();
        let queued = free.saturating_duration_since(now);
        if queued > self.way.queue || chance < self.way.loss {
            return None;
        }
        lock(&self.queued).push(queued.as_secs_f32() * 1000.0);
        // With what the internet puts in front of each.
        *free = free.max(now) + Duration::from_secs_f64((size + 28) as f64 * 8.0 / self.way.speed);
        Some(*free + self.way.delay)
    }
}

type Address = Arc<Mutex<Option<SocketAddr>>>;

/// Ada's line, which all that goes to and from the others goes along.
struct Line {
    from_ada: Arc<Road>,
    /// Where each of the others finds Ada.
    entries: Vec<SocketAddr>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Line {
    fn new(ada: SocketAddr, to_others: Way, to_ada: Way, others: usize) -> Self {
        let socket = |address: &str| {
            let socket = UdpSocket::bind(address).unwrap();
            let options = socket2::SockRef::from(&socket);
            options.set_recv_buffer_size(16 << 20).unwrap();
            options.set_send_buffer_size(16 << 20).unwrap();
            socket.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
            socket
        };
        let (from_ada, to_ada, stop) = (Road::new(to_others), Road::new(to_ada), Arc::new(AtomicBool::new(false)));
        let (mut entries, mut threads) = (Vec::new(), Vec::new());
        for _ in 0..others {
            let (at_ada, at_other) = (socket("[::1]:0"), socket("127.0.0.1:0"));
            entries.push(at_other.local_addr().unwrap());
            let (ada, other): (Address, Address) = (Arc::new(Mutex::new(Some(ada))), Arc::default());
            let clone = |socket: &UdpSocket| socket.try_clone().unwrap();
            let out = (clone(&at_ada), ada.clone(), clone(&at_other), other.clone(), from_ada.clone());
            for (from, sender, to, target, road) in [out, (at_other, other, at_ada, ada, to_ada.clone())] {
                threads.extend(carry(from, sender, to, target, road, stop.clone()));
            }
        }
        Self { from_ada, entries, stop, threads }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.threads.drain(..).for_each(|thread| thread.join().unwrap());
    }
}

fn carry(
    from: UdpSocket,
    sender: Address,
    to: UdpSocket,
    target: Address,
    road: Arc<Road>,
    stop: Arc<AtomicBool>,
) -> [JoinHandle<()>; 2] {
    let (under_way, arriving) = channel::<(Instant, Vec<u8>)>();
    let receive = spawn(move || {
        let (mut buffer, mut chance) = (vec![0; 65536], 0x2545_F491_4F6C_DD1D_u64);
        while !stop.load(Ordering::Relaxed) {
            let Ok((size, who)) = from.recv_from(&mut buffer) else { continue };
            *lock(&sender) = Some(who);
            chance ^= chance << 13;
            chance ^= chance >> 7;
            chance ^= chance << 17;
            if let Some(due) = road.take(size, (chance >> 11) as f64 / (1u64 << 53) as f64) {
                let _ = under_way.send((due, buffer[..size].to_vec()));
            }
        }
    });
    let send = spawn(move || {
        for (due, packet) in arriving {
            loop {
                let left = due.saturating_duration_since(Instant::now());
                match left {
                    Duration::ZERO => break,
                    left if left > Duration::from_millis(2) => sleep(left - Duration::from_millis(1)),
                    _ => std::thread::yield_now(),
                }
            }
            let target = *lock(&target);
            if let Some(target) = target {
                let _ = to.send_to(&packet, target);
            }
        }
    });
    [receive, send]
}

/// Ada and one or more others, each in their own home, on one server and in its voice channel if asked for.
struct Homes {
    ada: Client,
    others: Vec<Client>,
    line: Line,
    server: ServerId,
    lounge: EventId,
    files: TempDir,
    _copies: Vec<TempDir>,
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        sleep(Duration::from_millis(5));
    }
}

impl Homes {
    fn new(to_others: Way, to_ada: Way, others: usize, in_call: bool) -> Self {
        let copies: Vec<_> = (0..=others).map(|_| TempDir::new().unwrap()).collect();
        // By another kind of address than the others, so that they only reach Ada along the line.
        let ada = Client::start(copies[0].path(), Reach::OtherHome).unwrap();
        ada.set_display_name("Ada").unwrap();
        let server = ada.create_server("Friends").unwrap();
        let code = || InviteCode::parse(&ada.invite_code(server).unwrap()).unwrap();
        let line = Line::new(*code().address.ip_addrs().next().unwrap(), to_others, to_ada, others);
        let others: Vec<_> = std::iter::zip(&copies[1..], &line.entries)
            .map(|(copy, entry)| {
                let other = Client::start(copy.path(), Reach::ThisComputer).unwrap();
                other.set_display_name("Someone").unwrap();
                let InviteCode { invite, address } = code();
                let address = EndpointAddr::new(address.id).with_ip_addr(*entry);
                other.accept(InviteCode { invite, address }).unwrap();
                other
            })
            .collect();
        let lounge = ada.node().server(&server).unwrap().channels_of(ChannelKind::Voice).next().unwrap().id;
        let homes = Self { ada, others, line, server, lounge, files: TempDir::new().unwrap(), _copies: copies };
        let everyone = || std::iter::once(&homes.ada).chain(&homes.others);
        let members = |client: &Client| client.node().server(&server).map_or(0, |state| state.members.len());
        wait("them to meet", || everyone().all(|client| members(client) == everyone().count()));
        if in_call {
            everyone().for_each(|client| client.join_voice(server, lounge, false, false).unwrap());
            let there = |client: &Client| client.voice_members(server, lounge).len();
            wait("the call", || everyone().all(|client| there(client) == homes.others.len()));
        }
        homes
    }

    fn bo(&self) -> &Client {
        &self.others[0]
    }

    /// Has Bo fetch a file from Ada that is larger than there is time for.
    fn fetch(&self) -> Shared {
        let path = self.files.path().join("large.bin");
        let file = std::fs::File::create(&path).unwrap();
        // Takes no room on the disk.
        std::process::Command::new("fsutil").args(["sparse", "setflag"]).arg(&path).output().unwrap();
        file.set_len(20_000_000_000).unwrap();
        drop(file);
        let what = self.share(&path);
        self.bo().download(self.ada.node().me(), what.clone(), self.files.path()).unwrap();
        what
    }

    fn share(&self, path: &Path) -> Shared {
        let what = gather(&[path.to_owned()], Path::new("nowhere"), &mut |_, _| true).unwrap();
        let channel = self.ada.node().server(&self.server).unwrap().channels[0].id;
        self.ada.act(self.server, |node| node.share_files(self.server, channel, &what)).unwrap();
        wait("the message", || {
            let node = self.bo().node();
            node.server(&self.server).unwrap().messages(&channel).last().is_some_and(|m| m.text.contains("large"))
        });
        what.shared
    }
}

/// How long things took, in milliseconds.
#[derive(Default)]
struct Times(Vec<f32>);

impl Times {
    fn at(&mut self, part: f32) -> f32 {
        self.0.sort_by(f32::total_cmp);
        self.0.get(((self.0.len() as f32 * part) as usize).min(self.0.len().saturating_sub(1))).copied().unwrap_or(0.0)
    }

    fn describe(&mut self) -> String {
        format!("{:.0}/{:.0}/{:.0} ms", self.at(0.5), self.at(0.95), self.at(1.0))
    }
}

/// Ada and Bo talk, at 256 kbit/s each. How long each packet took to Bo and to Ada, and the part that was lost.
fn talk(homes: &Homes, start: Instant, length: Duration) -> [(Times, f32); 2] {
    let ways = [(&homes.ada, homes.bo()), (homes.bo(), &homes.ada)];
    std::thread::scope(|scope| {
        ways.map(|(from, to)| {
            let (said, heard) = (from.voice_said(), to.voice_heard());
            let count = (length.as_millis() / 20) as u32;
            scope.spawn(move || {
                for number in 0..count {
                    sleep((start + Duration::from_millis(20) * number).saturating_duration_since(Instant::now()));
                    let stamped = |size: usize| {
                        let mut packet = vec![0; size];
                        packet[..8].copy_from_slice(&(start.elapsed().as_micros() as u64).to_le_bytes());
                        packet
                    };
                    let _ = said.try_send((number, stamped(640), Some(stamped(160))));
                }
            });
            scope.spawn(move || {
                let mut times = Times::default();
                while start.elapsed() < length + Duration::from_millis(500) {
                    let Ok((_, _, packet)) = heard.try_recv() else {
                        sleep(Duration::from_micros(500));
                        continue;
                    };
                    let sent = u64::from_le_bytes(packet[..8].try_into().unwrap());
                    times.0.push((start.elapsed().as_micros() as u64).saturating_sub(sent) as f32 / 1000.0);
                }
                let lost = 1.0 - times.0.len() as f32 / count as f32;
                (times, lost)
            })
        })
        .map(|listener| listener.join().unwrap())
    })
}

/// What came of a shared screen for one of those who watch.
struct Watched {
    /// How long each picture took.
    times: Times,
    /// Pictures a second, and the longest time without a new one, in milliseconds.
    fps: f32,
    longest: f32,
    megabits: f32,
}

/// Ada shares a screen of 60 pictures a second, and all the others watch.
fn watch(homes: &Homes, start: Instant, length: Duration, bitrate: u32) -> Vec<Watched> {
    let (sender, pictures) = async_channel::bounded(16);
    let (rate, key) = (Arc::new(AtomicU32::new(bitrate)), Arc::new(AtomicBool::new(true)));
    let ask = {
        let (rate, key) = (rate.clone(), key.clone());
        move |ask| match ask {
            Ask::KeyFrame => key.store(true, Ordering::Relaxed),
            Ask::Bitrate(bitrate) => rate.store(bitrate, Ordering::Relaxed),
        }
    };
    homes.ada.start_sharing(pictures, bitrate, ask).unwrap();
    let ada = homes.ada.node().me();
    let shares = |other: &Client| other.sharers(homes.server, homes.lounge).contains(&ada);
    wait("the screen", || homes.others.iter().all(shares));
    let arriving: Vec<_> = homes.others.iter().map(|other| other.watch(ada).unwrap()).collect();
    let watched = std::thread::scope(|scope| {
        scope.spawn(move || {
            for n in 0.. {
                sleep((start + Duration::from_secs(1) * n / 60).saturating_duration_since(Instant::now()));
                if start.elapsed() > length {
                    break;
                }
                let key = key.swap(false, Ordering::Relaxed);
                let size = rate.load(Ordering::Relaxed) as usize / 8 / 60 * if key { 5 } else { 1 };
                let time_us = start.elapsed().as_micros() as u64;
                let _ = sender.try_send(Arc::new(VideoFrame { data: vec![0; size], key, time_us }));
            }
        });
        let watching = arriving.into_iter().map(|arriving| {
            scope.spawn(move || {
                let (mut times, mut bytes, mut last, mut longest) = (Times::default(), 0, None::<Instant>, 0f32);
                while start.elapsed() < length {
                    let Ok(picture) = arriving.try_recv() else {
                        sleep(Duration::from_micros(500));
                        continue;
                    };
                    times.0.push((start.elapsed().as_micros() as u64).saturating_sub(picture.time_us) as f32 / 1000.0);
                    bytes += picture.data.len();
                    let now = Instant::now();
                    longest = longest.max(last.replace(now).map_or(0.0, |last| (now - last).as_secs_f32() * 1000.0));
                }
                let seconds = length.as_secs_f32();
                let fps = times.0.len() as f32 / seconds;
                Watched { times, fps, longest, megabits: bytes as f32 * 8.0 / 1e6 / seconds }
            })
        });
        watching.collect::<Vec<_>>().into_iter().map(|one| one.join().unwrap()).collect()
    });
    homes.others.iter().for_each(Client::stop_watching);
    homes.ada.stop_sharing();
    watched
}

/// What goes on at once.
#[derive(Clone, Copy, Default)]
struct Busy {
    file: bool,
    call: bool,
    /// Bits a second.
    screen: Option<u32>,
    /// People besides Ada and Bo, who watch the screen too.
    more: usize,
}

/// Has them do all of it for some seconds, after some to settle down, and prints how it went.
fn try_out(name: &str, to_others: Way, to_ada: Way, busy: Busy, seconds: u64) {
    let homes = Homes::new(to_others, to_ada, 1 + busy.more, busy.call || busy.screen.is_some());
    let what = busy.file.then(|| homes.fetch());
    let arrived = || what.as_ref().map_or(0, |what| homes.bo().download_of(&what.id).unwrap().done);
    if busy.file {
        wait("the file to start", || arrived() > 0);
        sleep(Duration::from_secs(4));
    }
    let queued = || std::mem::take(&mut *lock(&homes.line.from_ada.queued));
    queued();
    let (start, before, length) = (Instant::now(), arrived(), Duration::from_secs(seconds));
    let (call, screen, bytes) = std::thread::scope(|scope| {
        let call = busy.call.then(|| scope.spawn(|| talk(&homes, start, length)));
        let screen = busy.screen.map_or_else(Vec::new, |bitrate| watch(&homes, start, length, bitrate));
        sleep((start + length).saturating_duration_since(Instant::now()));
        let bytes = arrived() - before;
        (call.map(|call| call.join().unwrap()), screen, bytes)
    });
    let mut line = format!("{name:<26}");
    if busy.file {
        let bits = bytes as f64 * 8.0 / start.elapsed().as_secs_f64().min(seconds as f64);
        line += &format!(" | file {:5.1} MB/s, {:3.0}%", bits / 8e6, bits / to_others.speed * 100.0);
    }
    line += &format!(" | router {}", Times(queued()).describe());
    if let Some([(mut to_bo, lost_to_bo), (mut to_ada, lost_to_ada)]) = call {
        line += &format!(" | voice {}, {:.1}% lost", to_bo.describe(), lost_to_bo * 100.0);
        line += &format!("; back {}, {:.1}% lost", to_ada.describe(), lost_to_ada * 100.0);
    }
    for Watched { mut times, fps, longest, megabits } in screen {
        line += &format!(" | screen {fps:.1} fps, {}, gap {longest:.0}, {megabits:.1} Mbit/s", times.describe());
    }
    println!("{line}");
}

const LINES: [(&str, Way, Way); 5] = [
    ("fibre, 500 Mbit/s", way(500.0, 8, 50, 0.0), way(500.0, 8, 50, 0.0)),
    ("cable, 20 up", way(20.0, 15, 300, 0.0), way(200.0, 15, 100, 0.0)),
    ("far away, 100 Mbit/s", way(100.0, 70, 100, 0.0), way(100.0, 70, 100, 0.0)),
    ("poor wireless, 50 Mbit/s", way(50.0, 10, 100, 0.01), way(50.0, 10, 100, 0.01)),
    ("slow, 5 up", way(5.0, 20, 500, 0.0), way(50.0, 20, 100, 0.0)),
];

/// All at the same time, or those that `EB_LINES` has the start of a name of.
fn on_each_line(busy: Busy, seconds: u64) {
    let chosen = std::env::var("EB_LINES").unwrap_or_default();
    std::thread::scope(|scope| {
        for (name, to_bo, to_ada) in LINES {
            if chosen.is_empty() || chosen.split(',').any(|start| name.starts_with(start)) {
                scope.spawn(move || try_out(name, to_bo, to_ada, busy, seconds));
            }
        }
    });
}

/// `cargo test -p earlybird-net homes -- --ignored --nocapture --test-threads=1`
#[test]
#[ignore = "a measurement"]
fn how_a_file_goes() {
    on_each_line(Busy { file: true, ..Busy::default() }, 10);
}

#[test]
#[ignore = "a measurement"]
fn how_a_file_goes_during_a_call() {
    on_each_line(Busy { file: true, call: true, ..Busy::default() }, 10);
}

#[test]
#[ignore = "a measurement"]
fn how_a_screen_goes() {
    on_each_line(Busy { call: true, screen: Some(8_000_000), ..Busy::default() }, 15);
}

#[test]
#[ignore = "a measurement"]
fn how_everything_goes_at_once() {
    on_each_line(Busy { file: true, call: true, screen: Some(8_000_000), more: 0 }, 15);
}

#[test]
#[ignore = "a measurement"]
fn how_a_screen_goes_to_three() {
    on_each_line(Busy { call: true, screen: Some(8_000_000), more: 2, ..Busy::default() }, 15);
}
