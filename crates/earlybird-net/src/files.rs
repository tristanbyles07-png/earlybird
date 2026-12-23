//! Fetching shared folders and files, straight from the computer they are on. One stream carries a whole share: the list
//! of what is in it, then the files, each asked for with how much of it is here already. So a download goes on where it
//! stopped, after a pause, a lost connection or a restart, and is not held up by many small files.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use earlybird_core::share::{Contents, Entry, MAX_CONTENTS_BYTES, PART, from_ms, open_shared, place};
use earlybird_core::{Key, PictureId, ShareId, Shared};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedMutexGuard, mpsc};
use tokio::task::{AbortHandle, spawn_blocking};
use tokio::time::{sleep, timeout};

use crate::lock;

/// Asked for in place of a picture, to say that a share follows.
pub(crate) const FILES: PictureId = *b"earlybird/files/1...............";
/// How long the other side may take to look up a share.
const ANSWER: Duration = Duration::from_secs(30);
const CHUNK: usize = 256 * 1024;
/// The same, during a call.
const PIECE: usize = 16 * 1024;
/// Instead of the size of a chunk: this file is not there any more, or not as it was.
const MISSED: u32 = u32::MAX;
/// Files asked for ahead of their arrival, so that small ones do not each take a trip there and back.
const AHEAD: usize = 512;
/// Chunks waiting to be written to disk.
const QUEUE: usize = 16;
/// The end of what arrived before a crash may not have reached the disk.
const DOUBTED: u64 = 4 * 1024 * 1024;
/// How many of the files that could not be fetched are named.
const MAX_LISTED: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadState {
    /// Under way, or waiting for whoever shares it to be online.
    Going,
    Paused,
    Done,
    Failed(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Download {
    pub what: Shared,
    pub from: Key,
    /// The folder or file it becomes.
    pub into: PathBuf,
    pub state: DownloadState,
    /// Files that had changed on the other side, or were gone.
    pub missed: Vec<String>,
}

/// A download as it is now.
#[derive(Clone, Debug)]
pub struct DownloadNow {
    pub download: Download,
    /// Something is arriving, or being looked for on this disk.
    pub running: bool,
    /// Bytes here so far.
    pub done: u64,
    /// Bytes a second.
    pub speed: f64,
}

#[derive(Default)]
pub(crate) struct Progress {
    done: AtomicU64,
    missed: Mutex<Vec<String>>,
}

pub(crate) struct Fetch {
    pub download: Download,
    pub progress: Arc<Progress>,
    /// The run under way and its number.
    pub run: Option<(u64, AbortHandle)>,
    pub failures: u32,
    pub not_before: Option<Instant>,
    /// Kept between runs, as it can be large.
    pub contents: Option<Arc<Contents>>,
    /// Held by whatever writes to the disk.
    pub busy: Arc<tokio::sync::Mutex<()>>,
    speed: f64,
    counted: u64,
}

impl Fetch {
    pub fn new(download: Download) -> Self {
        let progress = Progress { missed: Mutex::new(download.missed.clone()), ..Progress::default() };
        Self {
            download,
            progress: Arc::new(progress),
            run: None,
            failures: 0,
            not_before: None,
            contents: None,
            busy: Arc::default(),
            speed: 0.0,
            counted: 0,
        }
    }

    pub fn is_due(&self) -> bool {
        self.download.state == DownloadState::Going
            && self.run.is_none()
            && self.not_before.is_none_or(|at| Instant::now() >= at)
    }

    /// What a run needs to know.
    pub fn job(&self) -> Job {
        Job {
            what: self.download.what.clone(),
            into: self.download.into.clone(),
            contents: self.contents.clone(),
            progress: self.progress.clone(),
            busy: self.busy.clone(),
        }
    }

    pub fn now(&self) -> DownloadNow {
        DownloadNow {
            download: self.download.clone(),
            running: self.run.is_some(),
            done: self.progress.done.load(Ordering::Relaxed),
            speed: self.speed,
        }
    }

    pub fn stop(&mut self) {
        if let Some((_, run)) = self.run.take() {
            run.abort();
        }
        self.speed = 0.0;
    }
}

/// Everything on its way here, and who is fetching what from us.
#[derive(Default)]
pub(crate) struct Board {
    pub fetches: BTreeMap<ShareId, Fetch>,
    pub sending: Vec<(ShareId, Key)>,
    pub runs: u64,
}

impl Board {
    /// Once a second. Says whether there is something new to show.
    pub fn count(&mut self) -> bool {
        for fetch in self.fetches.values_mut().filter(|fetch| fetch.run.is_some()) {
            let done = fetch.progress.done.load(Ordering::Relaxed);
            let new = done.saturating_sub(fetch.counted) as f64;
            fetch.counted = done;
            fetch.speed = if fetch.speed == 0.0 { new } else { fetch.speed * 0.7 + new * 0.3 };
        }
        !self.sending.is_empty() || self.fetches.values().any(|fetch| fetch.run.is_some())
    }

    pub fn downloads(&self) -> Vec<Download> {
        self.fetches.values().map(|fetch| fetch.download.clone()).collect()
    }
}

/// Why a run ended without everything.
pub(crate) enum Stopped {
    /// Trying again later may help.
    Lost(anyhow::Error),
    /// It will not.
    Failed(String),
}

impl<E: Into<anyhow::Error>> From<E> for Stopped {
    fn from(error: E) -> Self {
        Self::Lost(error.into())
    }
}

/// What the disk is told to do.
enum Order {
    Open {
        index: usize,
        offset: u64,
    },
    Data(Vec<u8>),
    /// The file is complete, or will not come.
    Close {
        whole: bool,
    },
}

/// What a run needs to know.
pub(crate) struct Job {
    pub what: Shared,
    pub into: PathBuf,
    pub contents: Option<Arc<Contents>>,
    pub progress: Arc<Progress>,
    pub busy: Arc<tokio::sync::Mutex<()>>,
}

impl Job {
    fn place_of(what: &Shared, into: &Path, path: &str) -> PathBuf {
        if what.folder { place(into, path) } else { into.to_owned() }
    }
}

/// Fetches what is not here yet. `keep` is given the list once it is here.
pub(crate) async fn fetch(
    connection: Connection,
    job: Job,
    keep: impl FnOnce(&Arc<Contents>),
) -> Result<Vec<String>, Stopped> {
    // A run before this one may still be writing its last.
    let busy = job.busy.clone().lock_owned().await;
    let (mut send, mut recv) = connection.open_bi().await?;
    send.write_all(&FILES).await?;
    send.write_all(&job.what.id).await?;
    send.write_all(&[u8::from(job.contents.is_none())]).await?;
    let mut answer = [0];
    timeout(ANSWER, recv.read_exact(&mut answer)).await.context("no answer")??;
    if answer != [1] {
        return Err(Stopped::Failed("it is no longer shared".into()));
    }
    let contents = match job.contents {
        Some(contents) => contents,
        None => {
            let size = read_u32(&mut recv).await? as usize;
            if size > MAX_CONTENTS_BYTES {
                return Err(Stopped::Failed("the list of files is too large".into()));
            }
            let mut list = Vec::new();
            while list.len() < size {
                let more = recv.read_chunk((size - list.len()).min(CHUNK)).await?.context("the list ended early")?;
                list.extend_from_slice(&more);
            }
            let what = job.what.clone();
            let read = spawn_blocking(move || Contents::read(&what, &list)).await?;
            Arc::new(read.map_err(|error| Stopped::Failed(format!("{error:#}")))?)
        }
    };
    keep(&contents);

    let (need, mut needed) = mpsc::channel(AHEAD);
    let (asked, mut coming) = mpsc::channel(AHEAD);
    let (write, writes) = mpsc::channel(QUEUE);
    // Both end by themselves when this run does, as their channels close.
    let look = spawn_blocking({
        let (what, into, contents, progress) =
            (job.what.clone(), job.into.clone(), contents.clone(), job.progress.clone());
        move || look_at_disk(&what, &into, &contents, &progress, &need)
    });
    let disk = spawn_blocking({
        let (what, into, contents, progress) = (job.what, job.into, contents.clone(), job.progress.clone());
        move || write_to_disk(&what, &into, &contents, &progress, writes, busy)
    });

    let ask = async {
        while let Some((index, offset)) = needed.recv().await {
            if asked.send((index, offset)).await.is_err() {
                break;
            }
            let mut request = [0; 12];
            request[..4].copy_from_slice(&(index as u32).to_le_bytes());
            request[4..].copy_from_slice(&offset.to_le_bytes());
            send.write_all(&request).await?;
        }
        drop(asked);
        send.finish()?;
        anyhow::Ok(())
    };
    let receive = async {
        while let Some((index, offset)) = coming.recv().await {
            let Entry::File { bytes, .. } = &contents.entries[index] else { bail!("not a file") };
            if write.send(Order::Open { index, offset }).await.is_err() {
                return Ok(());
            }
            let mut at = offset;
            let whole = loop {
                match read_u32(&mut recv).await? {
                    0 => break at == *bytes,
                    MISSED => break false,
                    size => {
                        at += u64::from(size);
                        ensure!(size as usize <= CHUNK && at <= *bytes, "more arrived than there is");
                        let mut data = vec![0; size as usize];
                        recv.read_exact(&mut data).await?;
                        if write.send(Order::Data(data)).await.is_err() {
                            return Ok(());
                        }
                    }
                }
            };
            if write.send(Order::Close { whole }).await.is_err() {
                return Ok(());
            }
        }
        Ok(())
    };
    let network = tokio::try_join!(ask, receive);
    drop((write, needed, coming));
    // What went wrong on the disk is why the network stopped, if both did.
    for on_disk in [disk.await?, look.await?] {
        on_disk.map_err(|error| Stopped::Failed(format!("{error:#}")))?;
    }
    network?;
    Ok(lock(&job.progress.missed).clone())
}

async fn read_u32(recv: &mut RecvStream) -> Result<u32> {
    let mut bytes = [0; 4];
    recv.read_exact(&mut bytes).await?;
    Ok(u32::from_le_bytes(bytes))
}

pub(crate) fn part_of(path: &Path) -> PathBuf {
    let mut part = path.as_os_str().to_owned();
    part.push(PART);
    part.into()
}

/// Goes through the list, makes the folders, and asks for every file that is not here entirely.
fn look_at_disk(
    what: &Shared,
    into: &Path,
    contents: &Contents,
    progress: &Progress,
    need: &mpsc::Sender<(usize, u64)>,
) -> Result<()> {
    // Those that had changed may be back as they were.
    lock(&progress.missed).clear();
    progress.done.store(0, Ordering::Relaxed);
    if what.folder {
        fs::create_dir_all(into).with_context(|| format!("cannot make {}", into.display()))?;
    }
    let mut made = PathBuf::new();
    for (index, entry) in contents.entries.iter().enumerate() {
        if need.is_closed() {
            break;
        }
        let (path, bytes) = match entry {
            Entry::Folder(path) => {
                let at = place(into, path);
                fs::create_dir_all(&at).with_context(|| format!("cannot make {}", at.display()))?;
                continue;
            }
            Entry::File { path, bytes, .. } => (Job::place_of(what, into, path), *bytes),
        };
        // It only gets its own name once it is whole.
        if fs::symlink_metadata(&path).is_ok() {
            progress.done.fetch_add(bytes, Ordering::Relaxed);
            continue;
        }
        if let Some(folder) = path.parent()
            && folder != made
        {
            fs::create_dir_all(folder).with_context(|| format!("cannot make {}", folder.display()))?;
            made = folder.to_owned();
        }
        let here = fs::metadata(part_of(&path)).map_or(0, |part| part.len());
        let offset = here.min(bytes).saturating_sub(DOUBTED);
        progress.done.fetch_add(offset, Ordering::Relaxed);
        if need.blocking_send((index, offset)).is_err() {
            break;
        }
    }
    Ok(())
}

fn write_to_disk(
    what: &Shared,
    into: &Path,
    contents: &Contents,
    progress: &Progress,
    mut writes: mpsc::Receiver<Order>,
    _busy: OwnedMutexGuard<()>,
) -> Result<()> {
    let mut open: Option<(File, usize, u64)> = None;
    while let Some(write) = writes.blocking_recv() {
        match write {
            Order::Open { index, offset } => {
                let Entry::File { path, .. } = &contents.entries[index] else { bail!("not a file") };
                let part = part_of(&Job::place_of(what, into, path));
                let start = || {
                    let mut file = OpenOptions::new().create(true).truncate(false).write(true).open(&part)?;
                    file.set_len(offset)?;
                    file.seek(SeekFrom::End(0))?;
                    std::io::Result::Ok(file)
                };
                let file = start().with_context(|| format!("cannot write {}", part.display()))?;
                open = Some((file, index, offset));
            }
            Order::Data(data) => {
                let (file, _, written) = open.as_mut().context("nothing to write to")?;
                file.write_all(&data).context("cannot write to the disk")?;
                *written += data.len() as u64;
                progress.done.fetch_add(data.len() as u64, Ordering::Relaxed);
            }
            Order::Close { whole } => {
                let (file, index, written) = open.take().context("nothing to close")?;
                let Entry::File { path, changed_ms, .. } = &contents.entries[index] else { bail!("not a file") };
                let to = Job::place_of(what, into, path);
                let part = part_of(&to);
                if !whole {
                    drop(file);
                    let _ = fs::remove_file(&part);
                    progress.done.fetch_sub(written, Ordering::Relaxed);
                    let mut missed = lock(&progress.missed);
                    if missed.len() < MAX_LISTED {
                        missed.push(path.clone());
                    }
                    continue;
                }
                mark_as_foreign(&part);
                let _ = file.set_modified(from_ms(*changed_ms));
                drop(file);
                fs::rename(&part, &to).with_context(|| format!("cannot write {}", to.display()))?;
            }
        }
    }
    Ok(())
}

/// As browsers do, so that Windows asks before it runs a program someone else sent. Disks that are not NTFS cannot.
fn mark_as_foreign(path: &Path) {
    let mut mark = path.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    let _ = fs::write(mark, b"[ZoneTransfer]\r\nZoneId=3\r\n");
}

/// Removes what has not arrived entirely, and the folders left empty by that. What has arrived stays.
pub(crate) fn clear_parts(what: &Shared, into: &Path) {
    fn below(folder: &Path) {
        for one in fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(kind) = one.file_type() else { continue };
            if kind.is_dir() {
                below(&one.path());
            } else if one.file_name().to_string_lossy().ends_with(PART) {
                let _ = fs::remove_file(one.path());
            }
        }
        // Only works on an empty one.
        let _ = fs::remove_dir(folder);
    }
    if what.folder {
        below(into);
    } else {
        let _ = fs::remove_file(part_of(into));
    }
}

/// How fast to send, while a call is going on at either end: as fast as the way there takes without queueing up, which
/// is what would make the call lag.
struct Pace {
    /// Bytes a second.
    rate: f64,
    /// The shortest trip there and back, without a queue: over the last while, and the one that is being measured.
    best: Duration,
    next_best: Duration,
    since: Instant,
}

const SLOWEST: f64 = 64.0 * 1024.0;
const QUEUEING: Duration = Duration::from_millis(30);

impl Pace {
    fn new(trip: Duration) -> Self {
        Self { rate: 1024.0 * 1024.0, best: trip, next_best: trip, since: Instant::now() }
    }

    /// How long to wait after sending this much, given how long a trip takes now.
    fn after(&mut self, bytes: usize, trip: Duration) -> Duration {
        self.next_best = self.next_best.min(trip);
        if self.since.elapsed() > Duration::from_secs(30) {
            // The way there may have changed.
            (self.best, self.next_best, self.since) = (self.next_best, trip, Instant::now());
        }
        self.best = self.best.min(trip);
        let part = bytes as f64 / self.rate;
        if trip > self.best + QUEUEING {
            // Halved in a quarter of a second.
            self.rate = (self.rate * (-2.8 * part).exp()).max(SLOWEST);
        } else {
            // Doubled in two.
            self.rate *= (0.35 * part).exp();
        }
        Duration::from_secs_f64((bytes as f64 / self.rate).min(5.0))
    }
}

/// How long a trip there and back takes now.
fn trip(connection: &Connection) -> Duration {
    connection.paths().iter().find(|path| path.is_selected()).map_or(Duration::ZERO, |path| path.rtt())
}

/// Hands out a share, for as long as `root` says where it is: only while they may have it.
pub(crate) async fn serve(
    connection: &Connection,
    mut send: SendStream,
    recv: &mut RecvStream,
    root: impl Fn() -> Option<PathBuf>,
    list: impl FnOnce() -> Result<Vec<u8>>,
    in_call: impl Fn() -> bool,
) -> Result<()> {
    // Messages, pictures of people and screens go first.
    send.set_priority(-2)?;
    let mut wants_list = [0];
    timeout(ANSWER, recv.read_exact(&mut wants_list)).await.context("no question")??;
    let bytes = root().context("not shared with them").and_then(|_| list());
    let bytes = match bytes {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::debug!("something shared was refused: {error:#}");
            send.write_all(&[0]).await?;
            send.finish()?;
            return Ok(());
        }
    };
    let mut pace = Pace::new(trip(connection));
    send.write_all(&[1]).await?;
    if wants_list == [1] {
        send.write_all(&(bytes.len() as u32).to_le_bytes()).await?;
        write_paced(connection, &mut send, &bytes, &mut pace, &in_call).await?;
    }
    let contents = spawn_blocking(move || Contents::read_own(&bytes)).await??;
    let mut asked = Instant::now();
    let mut at = root().context("no longer shared")?;
    loop {
        let mut request = [0; 12];
        match recv.read_exact(&mut request).await {
            Ok(()) => {}
            Err(iroh::endpoint::ReadExactError::FinishedEarly(0)) => break,
            Err(error) => return Err(error.into()),
        }
        let (index, offset) = request.split_at(4);
        let index = u32::from_le_bytes(index.try_into()?) as usize;
        let mut offset = u64::from_le_bytes(offset.try_into()?);
        let Some(Entry::File { path, bytes, changed_ms }) = contents.entries.get(index) else { bail!("no such file") };
        let (total, changed) = (*bytes, *changed_ms);
        ensure!(offset <= total, "that is past the end");
        let open = {
            let (at, path) = (at.clone(), path.clone());
            move || {
                let mut file = open_shared(&at, &path, total, changed)?;
                file.seek(SeekFrom::Start(offset))?;
                read_some(file, total - offset)
            }
        };
        let mut reading = spawn_blocking(open);
        loop {
            let (file, data) = match reading.await? {
                Ok(read) => read,
                Err(error) => {
                    tracing::debug!("a shared file could not be read: {error:#}");
                    send.write_all(&MISSED.to_le_bytes()).await?;
                    break;
                }
            };
            // Zero, at the end, says so.
            send.write_all(&(data.len() as u32).to_le_bytes()).await?;
            if data.is_empty() {
                break;
            }
            offset += data.len() as u64;
            let left = total - offset;
            // The next while this one is on its way.
            reading = spawn_blocking(move || read_some(file, left));
            write_paced(connection, &mut send, &data, &mut pace, &in_call).await?;
            if asked.elapsed() > Duration::from_secs(1) {
                asked = Instant::now();
                at = root().context("no longer shared")?;
            }
        }
    }
    send.finish()?;
    // Until they have it all, or are gone.
    let _ = send.stopped().await;
    Ok(())
}

/// Sends at full speed, or in small pieces at the pace a call allows.
async fn write_paced(
    connection: &Connection,
    send: &mut SendStream,
    data: &[u8],
    pace: &mut Pace,
    in_call: impl Fn() -> bool,
) -> Result<()> {
    if !in_call() {
        send.write_all(data).await?;
        return Ok(());
    }
    for piece in data.chunks(PIECE) {
        send.write_all(piece).await?;
        sleep(pace.after(piece.len(), trip(connection))).await;
    }
    Ok(())
}

/// The next chunk of a file with this much left, which is empty only at its end.
fn read_some(mut file: File, left: u64) -> Result<(File, Vec<u8>)> {
    let mut data = vec![0; left.min(CHUNK as u64) as usize];
    file.read_exact(&mut data)?;
    Ok((file, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sending_makes_way_for_a_call() {
        let ms = Duration::from_millis;
        // A line that takes 1 MB a second, with 20 ms there and back when nothing queues.
        let (line, mut queued) = (1_000_000.0, 0.0);
        let mut pace = Pace::new(ms(20));
        let (mut sent, mut time, mut worst) = (0.0, 0.0, 0.0f64);
        while time < 60.0 {
            let trip = ms(20) + Duration::from_secs_f64(queued / line);
            let wait = pace.after(PIECE, trip).as_secs_f64();
            queued = f64::max(queued + PIECE as f64 - wait * line, 0.0);
            (sent, time) = (sent + PIECE as f64, time + wait);
            if time > 5.0 {
                worst = worst.max(queued / line);
            }
        }
        let used = sent / time / line;
        assert!(used > 0.6, "used only {used:.2} of the line");
        assert!(worst < 0.35, "a call would lag by {worst:.2} s");
    }
}
