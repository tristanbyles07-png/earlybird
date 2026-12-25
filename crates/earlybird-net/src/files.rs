//! Fetching shared folders and files, straight from the computer they are on. One stream carries a whole share: the list
//! of what is in it, then the files, each asked for with how much of it is here already. So a download goes on where it
//! stopped, after a pause, a lost connection or a restart, and is not held up by many small files.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use earlybird_core::share::{
    Contents, Entry, MAX_CONTENTS_BYTES, PART, from_ms, is_still, open_part, open_shared, place,
};
use earlybird_core::{EventId, FileLoad, Key, PictureId, ServerId, ShareId, Shared};
use earlybird_mailbox::PIECE;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedMutexGuard, mpsc};
use tokio::task::{AbortHandle, JoinHandle, spawn_blocking};
use tokio::time::timeout;

use crate::lock;

/// Asked for in place of a picture, to say that a share follows.
pub(crate) const FILES: PictureId = *b"earlybird/files/1...............";
/// How long the other side may take to look up a share.
const ANSWER: Duration = Duration::from_secs(30);
const CHUNK: usize = 256 * 1024;
/// Instead of the size of a chunk: that was all of it.
const WHOLE: u32 = 0;
/// The same: this file is not there any more, or not as it was.
const MISSED: u32 = u32::MAX;
/// Files asked for ahead of their arrival, so that small ones do not each take a trip there and back.
const AHEAD: usize = 512;
/// Chunks waiting to be written to disk.
const QUEUE: usize = 16;
/// The end of what arrived before a crash may not have reached the disk.
const DOUBTED: u64 = 4 * 1024 * 1024;
/// The longest list of files that goes through the mailbox. It has to be in the first piece.
const MAX_LIST: usize = 2 * 1024 * 1024;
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
    /// Nobody asked for it, and it is in a folder of ours until it is saved.
    pub by_itself: bool,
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
            by_itself: false,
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
    /// Those of `fetches` that came by themselves, into a folder of ours.
    pub kept: BTreeMap<ShareId, Kept>,
    /// What is not to be fetched by itself, or not again, and since when.
    pub settled: BTreeMap<ShareId, u64>,
}

/// Something that came by itself, or is about to.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Kept {
    /// The message it belongs to. It goes when that does.
    pub place: ServerId,
    pub message: EventId,
    pub at: u64,
}

/// The same, on the disk.
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct StoredKept {
    kept: Vec<(Kept, Download)>,
    settled: BTreeMap<ShareId, u64>,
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
        self.busy()
    }

    /// Whether something is on its way, here or to someone else.
    pub fn busy(&self) -> bool {
        !self.sending.is_empty() || self.fetches.values().any(|fetch| fetch.run.is_some())
    }

    /// What was asked for.
    pub fn downloads(&self) -> Vec<Download> {
        let asked = self.fetches.iter().filter(|(id, _)| !self.kept.contains_key(*id));
        asked.map(|(_, fetch)| fetch.download.clone()).collect()
    }

    pub fn stored_kept(&self) -> StoredKept {
        let kept = self.kept.iter();
        let kept = kept.filter_map(|(id, kept)| Some((kept.clone(), self.fetches.get(id)?.download.clone())));
        StoredKept { kept: kept.collect(), settled: self.settled.clone() }
    }

    pub fn open(downloads: Vec<Download>, stored: StoredKept) -> Self {
        let mut board = Self { settled: stored.settled, ..Self::default() };
        for (kept, download) in stored.kept {
            let id = download.what.id;
            // Unless someone cleared it away.
            if download.state == DownloadState::Done && !download.into.exists() {
                board.settled.insert(id, kept.at);
                continue;
            }
            board.kept.insert(id, kept);
            board.fetches.insert(id, Fetch::new(download));
        }
        board.fetches.extend(downloads.into_iter().map(|one| (one.what.id, Fetch::new(one))));
        board
    }

    /// Which of those that came by themselves have to go for so much more to fit in `room`: the oldest. Nothing if it will
    /// not fit, as others are still on their way.
    pub fn in_the_way(&self, bytes: u64, room: u64) -> Option<Vec<ShareId>> {
        let kept = self.kept.iter().filter_map(|(id, kept)| Some((kept.at, *id, &self.fetches.get(id)?.download)));
        let mut kept: Vec<_> = kept.collect();
        kept.sort_by_key(|(at, id, _)| (*at, *id));
        let mut taken: u64 = kept.iter().map(|(.., download)| download.what.bytes).sum();
        let mut gone = Vec::new();
        for (_, id, download) in kept {
            if taken + bytes <= room {
                break;
            }
            if download.state == DownloadState::Done {
                taken -= download.what.bytes;
                gone.push(id);
            }
        }
        (taken + bytes <= room).then_some(gone)
    }

    pub fn now(&self, id: &ShareId) -> Option<DownloadNow> {
        Some(DownloadNow { by_itself: self.kept.contains_key(id), ..self.fetches.get(id)?.now() })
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
    let contents = match job.contents.clone() {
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

    let (asked, mut coming) = mpsc::channel(AHEAD);
    let Disk { mut needed, write, work } = Disk::start(&job, &contents, busy);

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
                    WHOLE => break at == *bytes,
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
    work.finish().await?;
    network?;
    // Letting go before their last word would look as if we broke off, and they would think that we do not have it.
    tokio::spawn(async move { timeout(ANSWER, recv.read_exact(&mut [0])).await.is_ok() });
    Ok(lock(&job.progress.missed).clone())
}

/// What is on the disk already, and what is written there.
struct Disk {
    /// The files that are not here entirely, and how much of each is.
    needed: mpsc::Receiver<(usize, u64)>,
    write: mpsc::Sender<Order>,
    work: DiskWork,
}

/// Both end by themselves when a run does, as their channels close.
struct DiskWork {
    look: JoinHandle<Result<()>>,
    disk: JoinHandle<Result<()>>,
}

impl Disk {
    fn start(job: &Job, contents: &Arc<Contents>, busy: OwnedMutexGuard<()>) -> Self {
        let (need, needed) = mpsc::channel(AHEAD);
        let (write, writes) = mpsc::channel(QUEUE);
        let about = || (job.what.clone(), job.into.clone(), contents.clone(), job.progress.clone());
        let look = spawn_blocking({
            let (what, into, contents, progress) = about();
            move || look_at_disk(&what, &into, &contents, &progress, &need)
        });
        let disk = spawn_blocking({
            let (what, into, contents, progress) = about();
            move || write_to_disk(&what, &into, &contents, &progress, writes, busy)
        });
        Self { needed, write, work: DiskWork { look, disk } }
    }
}

impl DiskWork {
    /// What went wrong on the disk is why the network stopped, if both did. So this is asked first.
    async fn finish(self) -> Result<(), Stopped> {
        for on_disk in [self.disk.await?, self.look.await?] {
            on_disk.map_err(|error| Stopped::Failed(format!("{error:#}")))?;
        }
        Ok(())
    }
}

/// A piece that is on its way.
pub(crate) type Coming = Pin<Box<dyn Future<Output = Result<Vec<u8>>> + Send>>;

/// Fetches what is not here yet from a share as one run of bytes. `piece` gets the piece with a number.
pub(crate) async fn fetch_run(
    job: Job,
    load: &FileLoad,
    piece: impl Fn(u32) -> Coming,
    keep: impl FnOnce(&Arc<Contents>),
) -> Result<Vec<String>, Stopped> {
    let busy = job.busy.clone().lock_owned().await;
    let mut here: Option<(u32, Vec<u8>)> = None;
    let contents = match job.contents.clone() {
        Some(contents) => contents,
        None => {
            let first = piece(0).await?;
            let read = first.get(..load.list as usize).context("the list ended early");
            let read = read.and_then(|list| Contents::read(&job.what, list));
            let read = read.map_err(|error| Stopped::Failed(format!("{error:#}")))?;
            here = Some((0, first));
            Arc::new(read)
        }
    };
    keep(&contents);
    let mut starts = Vec::with_capacity(contents.entries.len());
    let mut end = u64::from(load.list);
    for entry in &contents.entries {
        starts.push(end);
        if let Entry::File { bytes, .. } = entry {
            end += bytes;
        }
    }
    if end != load.bytes {
        return Err(Stopped::Failed("the list of files does not match".into()));
    }
    let Disk { mut needed, write, work } = Disk::start(&job, &contents, busy);
    let receive = async {
        while let Some((index, offset)) = needed.recv().await {
            let Entry::File { bytes, .. } = &contents.entries[index] else { bail!("not a file") };
            if write.send(Order::Open { index, offset }).await.is_err() {
                return Ok(());
            }
            let (mut at, end) = (starts[index] + offset, starts[index] + bytes);
            while at < end {
                let number = u32::try_from(at / PIECE as u64)?;
                if here.as_ref().is_none_or(|(there, _)| *there != number) {
                    here = Some((number, piece(number).await?));
                }
                let from = (at % PIECE as u64) as usize;
                let data = here.as_ref().and_then(|(_, data)| data.get(from..)).unwrap_or_default();
                let data = &data[..data.len().min(CHUNK).min((end - at) as usize)];
                ensure!(!data.is_empty(), "a piece is too short");
                at += data.len() as u64;
                if write.send(Order::Data(data.to_vec())).await.is_err() {
                    return Ok(());
                }
            }
            if write.send(Order::Close { whole: true }).await.is_err() {
                return Ok(());
            }
        }
        Ok(())
    };
    let network = receive.await;
    drop((write, needed));
    work.finish().await?;
    network?;
    Ok(lock(&job.progress.missed).clone())
}

/// Something we share as one run of bytes, to be read a piece at a time.
pub(crate) struct Run {
    root: PathBuf,
    list: Vec<u8>,
    /// Each with where it starts.
    files: Vec<(u64, Entry)>,
    bytes: u64,
}

impl Run {
    /// Nothing if the list of what is in it is too long.
    pub fn new(root: PathBuf, list: Vec<u8>) -> Result<Option<Self>> {
        if list.len() > MAX_LIST {
            return Ok(None);
        }
        let mut bytes = list.len() as u64;
        let mut files = Vec::new();
        for entry in Contents::read_own(&list)?.entries {
            if let Entry::File { bytes: more, .. } = &entry {
                let start = bytes;
                bytes += more;
                files.push((start, entry));
            }
        }
        Ok(Some(Self { root, list, files, bytes }))
    }

    /// Reads all of it once, to say what each piece should be. Fails if something is not what it was when it was shared.
    pub fn load(&self, share: ShareId) -> Result<FileLoad> {
        let count = self.bytes.div_ceil(PIECE as u64) as u32;
        let pieces = (0..count).map(|number| Ok(FileLoad::hash(&self.piece(number)?))).collect::<Result<_>>()?;
        Ok(FileLoad { share, list: self.list.len() as u32, bytes: self.bytes, pieces })
    }

    pub fn piece(&self, number: u32) -> Result<Vec<u8>> {
        let from = u64::from(number) * PIECE as u64;
        let to = (from + PIECE as u64).min(self.bytes);
        let mut data = Vec::with_capacity((to - from) as usize);
        if let Some(list) = self.list.get(from as usize..) {
            data.extend_from_slice(&list[..list.len().min(PIECE)]);
        }
        for (start, entry) in &self.files {
            let Entry::File { path, bytes, changed_ms } = entry else { continue };
            let (first, last) = ((*start).max(from), (start + bytes).min(to));
            if first >= last {
                continue;
            }
            let mut file = open_shared(&self.root, path, *bytes, *changed_ms)?;
            file.seek(SeekFrom::Start(first - start))?;
            let had = data.len();
            data.resize(had + (last - first) as usize, 0);
            file.read_exact(&mut data[had..])?;
            ensure!(is_still(&file.metadata()?, *bytes, *changed_ms), "it has changed since it was shared");
        }
        Ok(data)
    }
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
                let Entry::File { path, bytes, .. } = &contents.entries[index] else { bail!("not a file") };
                let part = part_of(&Job::place_of(what, into, path));
                let file =
                    open_part(&part, offset, *bytes).with_context(|| format!("cannot write {}", part.display()))?;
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

/// Hands out a share, for as long as `root` says where it is: only while they may have it. Returns whether they have all
/// of it now.
pub(crate) async fn serve(
    mut send: SendStream,
    recv: &mut RecvStream,
    root: impl Fn() -> Option<PathBuf>,
    list: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<bool> {
    // Calls, messages, pictures of people and screens go first.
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
            return Ok(false);
        }
    };
    send.write_all(&[1]).await?;
    if wants_list == [1] {
        send.write_all(&(bytes.len() as u32).to_le_bytes()).await?;
        send.write_all(&bytes).await?;
    }
    let contents = spawn_blocking(move || Contents::read_own(&bytes)).await??;
    let mut asked = Instant::now();
    let mut all = true;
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
                    all = false;
                    send.write_all(&MISSED.to_le_bytes()).await?;
                    break;
                }
            };
            if data.is_empty() {
                // It is no good if someone wrote to it meanwhile.
                let good = file.metadata().is_ok_and(|now| is_still(&now, total, changed));
                all &= good;
                send.write_all(&if good { WHOLE } else { MISSED }.to_le_bytes()).await?;
                break;
            }
            send.write_all(&(data.len() as u32).to_le_bytes()).await?;
            offset += data.len() as u64;
            let left = total - offset;
            // The next while this one is on its way.
            reading = spawn_blocking(move || read_some(file, left));
            send.write_all(&data).await?;
            if asked.elapsed() > Duration::from_secs(1) {
                asked = Instant::now();
                at = root().context("no longer shared")?;
            }
        }
    }
    send.finish()?;
    // Until they have it all, or are gone.
    Ok(matches!(send.stopped().await, Ok(None)) && all)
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
    fn the_oldest_make_room() {
        let one = |n: u8, bytes, state| {
            let what = Shared { id: [n; 32], folder: false, name: format!("{n}"), bytes, files: 1 };
            let kept = Kept { place: [0; 32], message: [n; 32], at: n.into() };
            (kept, Download { what, from: [1; 32], into: std::env::temp_dir(), state, missed: Vec::new() })
        };
        let (done, going) = (DownloadState::Done, DownloadState::Going);
        let kept = vec![one(3, 20, done.clone()), one(1, 30, going), one(2, 30, done.clone()), one(4, 10, done)];
        let board = Board::open(Vec::new(), StoredKept { kept, settled: BTreeMap::new() });
        assert_eq!(board.in_the_way(10, 100), Some(vec![]));
        assert_eq!(board.in_the_way(11, 100), Some(vec![[2; 32]]));
        assert_eq!(board.in_the_way(50, 100), Some(vec![[2; 32], [3; 32]]));
        // What is still on its way stays.
        assert_eq!(board.in_the_way(71, 100), None);
    }
}
