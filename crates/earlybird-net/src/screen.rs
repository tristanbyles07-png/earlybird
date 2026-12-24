//! Screen sharing between copies. Datagrams say who is sharing and who is watching; each watcher gets a stream of
//! their own with the encoded pictures. A watcher who falls behind has pictures skipped until a key frame, so they never
//! hold back the others. Copies from before screen sharing ignore all of it.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use earlybird_core::{Key, VideoFrame};
use iroh::endpoint::{Connection, RecvStream};
use tokio::sync::mpsc;

use crate::line::{Flow, Transit};

/// Starts every screen stream, so anything else arriving that way is refused.
const MAGIC: [u8; 4] = *b"EBS1";
const MAX_PICTURE: usize = 4 * 1024 * 1024;
/// How long pictures may be under way, and how many, before a watcher is taken to be behind: 45 at 60 a second.
const MAX_LATE: Duration = Duration::from_millis(750);
const MAX_IN_FLIGHT: usize = 45;
/// Pictures waiting to be written to one watcher's stream.
const QUEUE: usize = 16;
/// The least time between requests for a key frame.
const KEY_GAP: Duration = Duration::from_millis(500);

/// What the network asks of whatever makes the pictures of our screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// A picture that someone can start from.
    KeyFrame,
    /// Pictures of about this many bits a second, no more than we said they would have.
    Bitrate(u32),
}

type Asking = Arc<dyn Fn(Ask) + Send + Sync>;

/// Our screen, while we offer it.
pub(crate) struct Offer {
    pub share: u32,
    ask: Asking,
    flow: Flow,
    pub watchers: BTreeMap<Key, Watcher>,
    asked_key: Option<Instant>,
    /// The part of the packets to watchers that were lost, over the last second.
    pub loss: f32,
}

impl Offer {
    pub fn new(share: u32, bitrate: u32, ask: Asking) -> Self {
        Self { share, ask, flow: Flow::new(bitrate), watchers: BTreeMap::new(), asked_key: None, loss: 0.0 }
    }

    /// Several times a second: asks for pictures of the size everyone watching can keep up with. `round_trip` says how
    /// long an answer from someone takes.
    pub fn adapt(&mut self, round_trip: impl Fn(&Key) -> Duration) {
        let watchers = self.watchers.iter_mut().map(|(key, watcher)| (&mut watcher.transit, round_trip(key)));
        if let Some(bitrate) = self.flow.judge(watchers, Instant::now()) {
            (self.ask)(Ask::Bitrate(bitrate));
        }
    }

    /// Passes one picture to everyone watching.
    pub fn send(&mut self, picture: &Arc<VideoFrame>) {
        // A stream that broke is started again when its watcher next asks.
        self.watchers.retain(|_, watcher| !watcher.pictures.is_closed());
        let mut key_wanted = false;
        for watcher in self.watchers.values_mut() {
            key_wanted |= watcher.queue(picture);
        }
        if key_wanted && self.asked_key.is_none_or(|at| at.elapsed() >= KEY_GAP) {
            self.asked_key = Some(Instant::now());
            (self.ask)(Ask::KeyFrame);
        }
    }
}

pub(crate) struct Watcher {
    pictures: mpsc::Sender<Arc<VideoFrame>>,
    pub heard: Instant,
    sent: u32,
    transit: Transit,
    /// Pictures are being skipped until a key frame can start them again.
    behind: bool,
    /// Packets sent and lost on their connection when last counted.
    pub packets: (u64, u64),
}

impl Watcher {
    /// A new watcher, and the pictures to write to their stream.
    pub fn new() -> (Self, mpsc::Receiver<Arc<VideoFrame>>) {
        let (pictures, queued) = mpsc::channel(QUEUE);
        let watcher = Self {
            pictures,
            heard: Instant::now(),
            sent: 0,
            transit: Transit::default(),
            behind: true,
            packets: (0, 0),
        };
        (watcher, queued)
    }

    /// They say this many pictures have arrived; `key_wanted` when they lost their place.
    pub fn report(&mut self, arrived: u32, key_wanted: bool) {
        self.heard = Instant::now();
        self.transit.left(self.sent.saturating_sub(arrived) as usize, self.heard);
        self.behind |= key_wanted;
    }

    /// Queues the picture unless they are behind. True if a key frame would let them catch up.
    fn queue(&mut self, picture: &Arc<VideoFrame>) -> bool {
        let in_flight = self.transit.count();
        if self.behind {
            let room = in_flight <= MAX_IN_FLIGHT / 3;
            if !(room && picture.key) {
                return room;
            }
            self.behind = false;
        } else if in_flight >= MAX_IN_FLIGHT || self.transit.age(Instant::now()) > MAX_LATE {
            (self.behind, self.transit.skipped) = (true, true);
            return false;
        }
        match self.pictures.try_send(picture.clone()) {
            Ok(()) => {
                self.sent += 1;
                self.transit.sent(picture.data.len(), Instant::now());
            }
            Err(_) => (self.behind, self.transit.skipped) = (true, true),
        }
        false
    }
}

/// Writes a watcher's pictures to a stream of their own, until the share or their watching ends.
pub(crate) async fn write_pictures(
    connection: Connection,
    share: u32,
    mut pictures: mpsc::Receiver<Arc<VideoFrame>>,
) -> Result<()> {
    let mut stream = connection.open_uni().await?;
    // Chat and syncing go first.
    let _ = stream.set_priority(-1);
    let mut header = [0; 8];
    header[..4].copy_from_slice(&MAGIC);
    header[4..].copy_from_slice(&share.to_le_bytes());
    stream.write_all(&header).await?;
    while let Some(picture) = pictures.recv().await {
        let mut head = [0; 13];
        head[..4].copy_from_slice(&(picture.data.len() as u32).to_le_bytes());
        head[4] = u8::from(picture.key);
        head[5..].copy_from_slice(&picture.time_us.to_le_bytes());
        stream.write_all(&head).await?;
        stream.write_all(&picture.data).await?;
    }
    stream.finish()?;
    Ok(())
}

/// Which share a new stream belongs to.
pub(crate) async fn read_header(stream: &mut RecvStream) -> Result<u32> {
    let mut header = [0; 8];
    stream.read_exact(&mut header).await?;
    ensure!(header[..4] == MAGIC, "not a screen stream");
    Ok(u32::from_le_bytes(header[4..].try_into()?))
}

pub(crate) async fn read_picture(stream: &mut RecvStream) -> Result<VideoFrame> {
    let mut head = [0; 13];
    stream.read_exact(&mut head).await?;
    let length = u32::from_le_bytes(head[..4].try_into()?) as usize;
    ensure!(length <= MAX_PICTURE, "a picture too large to be real");
    let mut data = vec![0; length];
    stream.read_exact(&mut data).await?;
    Ok(VideoFrame { data, key: head[4] == 1, time_us: u64::from_le_bytes(head[5..].try_into()?) })
}

/// Someone else's screen, while we watch it.
pub(crate) struct Watching {
    pub from: Key,
    pub share: u32,
    pictures: async_channel::Sender<Arc<VideoFrame>>,
    /// Pictures received on the current stream, reported back so they know we keep up.
    pub arrived: u32,
    /// The viewer could not keep up, so pictures are dropped until a key frame.
    skipping: bool,
    asked_key: Option<Instant>,
}

impl Watching {
    pub fn new(from: Key, share: u32, pictures: async_channel::Sender<Arc<VideoFrame>>) -> Self {
        Self { from, share, pictures, arrived: 0, skipping: false, asked_key: None }
    }

    /// A new stream from them has started.
    pub fn restart(&mut self) {
        self.arrived = 0;
        self.skipping = false;
    }

    pub fn deliver(&mut self, picture: VideoFrame) {
        self.arrived += 1;
        if self.skipping && !picture.key {
            return;
        }
        self.skipping = self.pictures.try_send(Arc::new(picture)).is_err();
    }

    /// The viewer cannot go on from the pictures it has.
    pub fn lose(&mut self) {
        self.skipping = true;
    }

    /// Whether to ask for a key frame now, having dropped pictures.
    pub fn key_wanted(&mut self) -> bool {
        let ask = self.skipping && self.asked_key.is_none_or(|at| at.elapsed() >= Duration::from_secs(1));
        if ask {
            self.asked_key = Some(Instant::now());
        }
        ask
    }
}

/// Someone who says they are sharing.
pub(crate) struct Listing {
    pub share: u32,
    /// The start of the voice channel's id.
    pub channel: [u8; 8],
    pub heard: Instant,
}

/// Screens being shared, ours and others'.
#[derive(Default)]
pub(crate) struct ScreenBoard {
    pub offer: Option<Offer>,
    pub watching: Option<Watching>,
    pub listings: BTreeMap<Key, Listing>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(key: bool) -> Arc<VideoFrame> {
        Arc::new(VideoFrame { data: Vec::new(), key, time_us: 0 })
    }

    #[test]
    fn a_watcher_who_falls_behind_skips_to_the_next_key_frame() {
        let (mut watcher, mut queued) = Watcher::new();
        // A stream starts with a key frame, which is asked for.
        assert!(watcher.queue(&picture(false)));
        assert!(!watcher.queue(&picture(true)));
        // Nothing is reported arrived, so after the limit the rest are skipped.
        for _ in 0..100 {
            watcher.queue(&picture(false));
            while queued.try_recv().is_ok() {}
        }
        assert_eq!(watcher.sent as usize, MAX_IN_FLIGHT);
        // No key frame is asked for while their line is still full.
        assert!(!watcher.queue(&picture(false)));
        // Once pictures arrive there is room again, and they resume at a key frame.
        watcher.report(watcher.sent, false);
        assert!(watcher.queue(&picture(false)));
        assert!(!watcher.queue(&picture(true)));
        assert_eq!(watcher.sent as usize, MAX_IN_FLIGHT + 1);
    }

    #[test]
    fn a_watcher_who_lost_their_place_gets_a_key_frame_first() {
        let (mut watcher, _queued) = Watcher::new();
        watcher.queue(&picture(true));
        watcher.report(1, true);
        assert!(watcher.queue(&picture(false)));
        assert_eq!(watcher.sent, 1);
    }

    #[test]
    fn a_slow_viewer_drops_pictures_until_a_key_frame() {
        let (sender, viewer) = async_channel::bounded(2);
        let mut watching = Watching::new([1; 32], 7, sender);
        for _ in 0..5 {
            watching.deliver((*picture(false)).clone());
        }
        assert_eq!((watching.arrived, viewer.len()), (5, 2));
        assert!(watching.key_wanted());
        assert!(!watching.key_wanted(), "asked again at once");
        while viewer.try_recv().is_ok() {}
        watching.deliver((*picture(false)).clone());
        assert!(viewer.is_empty());
        watching.deliver((*picture(true)).clone());
        assert_eq!(viewer.len(), 1);
    }

    #[test]
    fn a_viewer_with_a_damaged_picture_asks_for_a_key_frame() {
        let (sender, viewer) = async_channel::bounded(8);
        let mut watching = Watching::new([1; 32], 7, sender);
        watching.deliver((*picture(true)).clone());
        assert!(!watching.key_wanted());
        watching.lose();
        assert!(watching.key_wanted());
        watching.deliver((*picture(false)).clone());
        assert_eq!(viewer.len(), 1, "it cannot use this one");
        watching.deliver((*picture(true)).clone());
        assert_eq!(viewer.len(), 2);
        assert!(!watching.key_wanted());
    }
}
