//! Leaving files in the mailbox for friends who are away, and fetching those left for us.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use earlybird_core::{FileLoad, FileParcel, Key, Load, ParcelId, ParcelKey, ShareId, now_ms};
use earlybird_mailbox::{Answer, Ask, LOCK, MAX_IDS, MAX_PEOPLE};
use tokio::task::spawn_blocking;
use tokio::time::Instant;

use super::Hub;
use super::mail::{TOGETHER, TRY_AGAIN};
use crate::files::{self, DownloadState, Run, Stopped};
use crate::lock;
use crate::mail::Mail;

const LOOK_AGAIN: Duration = Duration::from_secs(5 * 60);
/// How long a file that we know nothing of may wait for the message it belongs to.
const UNKNOWN_MS: u64 = 3 * 24 * 60 * 60 * 1000;

/// A file that waits for us in the mailbox.
#[derive(Clone)]
pub(super) struct LeftFile {
    pub from: Key,
    pub key: ParcelKey,
    pub load: FileLoad,
    pub left_ms: u64,
}

impl Hub {
    pub(super) async fn file_loop(self: Arc<Self>) {
        let Some(mail) = &self.post.mail else { return };
        let (mut failures, mut again) = (0u32, Instant::now() + LOOK_AGAIN);
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(again) => {}
                () = self.post.wake_files.notified() => tokio::time::sleep(TOGETHER).await,
            }
            let result = self.leave_files(mail).await;
            lock(&self.shared.mail).leaving.clear();
            if let Err(error) = result {
                tracing::debug!("a file is not in the mailbox: {error:#}");
                again = Instant::now() + (TRY_AGAIN * (1 << failures.min(6))).min(LOOK_AGAIN);
                failures += 1;
            } else {
                (failures, again) = (0, Instant::now() + LOOK_AGAIN);
            }
            self.changed();
        }
    }

    async fn leave_files(&self, mail: &Mail) -> Result<()> {
        let back = {
            let mut node = lock(&self.shared.node);
            node.tidy_file_mail(now_ms())?;
            node.files_to_take_back()
        };
        for some in back.chunks(MAX_IDS) {
            let ids = some.iter().map(|(_, parcel)| parcel.key.id).collect();
            mail.ask(&Ask::TakeBack { ids }).await?;
            let mut node = lock(&self.shared.node);
            some.iter().try_for_each(|(id, _)| node.set_file_parcel(id, None))?;
        }
        // Whether we may leave anything shows once the mailbox has been asked what is there for us.
        if !lock(&self.shared.mail).is_open() {
            return Ok(());
        }
        let lacking = lock(&self.shared.node).lacking_files(now_ms());
        for (id, _) in lacking {
            // Someone may have come, or got it, while the one before was on its way.
            let mut to = lock(&self.shared.node).lacks_file(&id, now_ms());
            {
                let online = lock(&self.shared.online);
                to.retain(|who| !online.contains(who));
            }
            if to.is_empty() || lock(&self.shared.mail).unfit.contains(&id) || !self.find_lookers(mail, &to).await? {
                continue;
            }
            {
                let board = lock(&self.shared.mail);
                to.retain(|who| board.looks.contains(who));
            }
            if !to.is_empty() {
                self.leave_file(mail, id, to).await?;
            }
        }
        Ok(())
    }

    async fn leave_file(&self, mail: &Mail, id: ShareId, to: BTreeSet<Key>) -> Result<()> {
        let parcel = lock(&self.shared.node).file_parcel(&id).cloned();
        let there = match &parcel {
            None => None,
            Some(parcel) => {
                let Answer::StillThere(left) = mail.ask(&Ask::StillThere { ids: vec![parcel.key.id] }).await? else {
                    bail!("an odd answer");
                };
                let left = left.into_iter().next();
                if parcel.whole {
                    let waiting = left.as_ref().map_or(&[][..], |left| &left.waiting);
                    lock(&self.shared.node).file_still_waits_for(&id, waiting)?;
                }
                left
            }
        };
        let (mut parcel, pieces) = match parcel.zip(there) {
            Some((mut parcel, there)) => {
                let new: BTreeSet<Key> = to.into_iter().filter(|who| !there.waiting.contains(who)).collect();
                if !new.is_empty() {
                    let to = self.keys_for(mail, &parcel.key, &new);
                    let answer = mail.ask(&Ask::AlsoFor { id: parcel.key.id, to }).await?;
                    ensure!(answer == Answer::Done, "nobody else can have it: {answer:?}");
                    parcel.waiting = there.waiting.into_iter().chain(new).collect();
                    lock(&self.shared.node).set_file_parcel(&id, Some(parcel.clone()))?;
                }
                (parcel, there.pieces)
            }
            None => match self.announce_file(mail, id, to).await? {
                Some(parcel) => (parcel, Vec::new()),
                None => return Ok(()),
            },
        };
        if parcel.whole {
            return Ok(());
        }
        let Some(run) = self.run_of(id).await? else { return Ok(()) };
        let run = Arc::new(run);
        let count = parcel.load.pieces.len() as u32;
        for number in 0..count {
            lock(&self.shared.mail).leaving.insert(id, number as f32 / count as f32);
            let _ = self.updates.try_send(crate::Update::Files);
            if pieces.contains(&number) {
                continue;
            }
            // Taken back next time.
            if lock(&self.shared.node).my_share(&id).is_none() {
                return Ok(());
            }
            let (key, load) = (parcel.key.clone(), parcel.load.clone());
            let locked = spawn_blocking({
                let run = run.clone();
                move || {
                    let piece = run.piece(number)?;
                    // Someone has written to it meanwhile.
                    if load.is_piece(number, &piece) { key.lock_piece(number, &piece).map(Some) } else { Ok(None) }
                }
            });
            let locked = match locked.await? {
                Ok(Some(locked)) => locked,
                Ok(None) | Err(_) => {
                    lock(&self.shared.mail).unfit.insert(id);
                    mail.ask(&Ask::TakeBack { ids: vec![parcel.key.id] }).await?;
                    return lock(&self.shared.node).set_file_parcel(&id, None);
                }
            };
            let shared = self.shared.clone();
            let in_call = move || lock(&shared.voice).mine.is_some();
            let answer = mail.put(parcel.key.id, number, locked, in_call).await?;
            ensure!(answer == Answer::Done, "a piece was not taken: {answer:?}");
        }
        let answer = mail.ask(&Ask::Finish { id: parcel.key.id }).await?;
        ensure!(answer == Answer::Done, "it is not whole: {answer:?}");
        parcel.whole = true;
        lock(&self.shared.node).set_file_parcel(&id, Some(parcel))
    }

    /// Has a share ready to be read, unless it is not what it was.
    async fn run_of(&self, id: ShareId) -> Result<Option<Run>> {
        let found = {
            let node = lock(&self.shared.node);
            node.my_share(&id).map(|root| Ok::<_, anyhow::Error>((root, node.share_contents(&id)?))).transpose()?
        };
        let Some((root, list)) = found else { return Ok(None) };
        let run = Run::new(root, list)?;
        if run.is_none() {
            lock(&self.shared.mail).unfit.insert(id);
        }
        Ok(run)
    }

    /// Tells the mailbox that a file is coming. Nothing if it cannot.
    async fn announce_file(&self, mail: &Mail, id: ShareId, to: BTreeSet<Key>) -> Result<Option<FileParcel>> {
        let Some(run) = self.run_of(id).await? else { return Ok(None) };
        let Ok(load) = spawn_blocking(move || run.load(id)).await? else {
            lock(&self.shared.mail).unfit.insert(id);
            return Ok(None);
        };
        let (key, contents) = ParcelKey::lock(&Load::File(load.clone()))?;
        let pieces = load.pieces.len() as u32;
        let bytes = load.bytes + u64::from(pieces) * LOCK as u64;
        let ask = Ask::LeaveFile { id: key.id, to: self.keys_for(mail, &key, &to), contents, pieces, bytes };
        let answer = mail.ask(&ask).await?;
        lock(&self.shared.mail).no_room_for_files = answer == Answer::Full;
        match answer {
            Answer::Done => {}
            Answer::Full | Answer::NotLetIn => return Ok(None),
            other => bail!("the mailbox does not take it: {other:?}"),
        }
        let parcel = FileParcel { key, load, at: now_ms(), whole: false, waiting: to };
        lock(&self.shared.node).set_file_parcel(&id, Some(parcel.clone()))?;
        Ok(Some(parcel))
    }

    fn keys_for(&self, mail: &Mail, key: &ParcelKey, to: &BTreeSet<Key>) -> Vec<(Key, Vec<u8>)> {
        // A key that is none cannot be locked for.
        let keys = to.iter().filter_map(|who| Some((*who, key.for_one(mail.secret(), who).ok()?)));
        keys.take(MAX_PEOPLE).collect()
    }

    /// Notes which files wait for us, and which of them we are done with.
    pub(super) fn sort_files(&self, left: Vec<(ParcelId, LeftFile)>, now: u64) -> Vec<ParcelId> {
        let known: BTreeSet<(Key, ShareId)> = {
            let node = lock(&self.shared.node);
            node.recent_cards(now).into_iter().map(|card| (card.from, card.what.id)).collect()
        };
        let mut done = Vec::new();
        let mut waiting = std::collections::BTreeMap::new();
        {
            let board = lock(&self.shared.files);
            for (id, file) in left {
                let share = &file.load.share;
                let here = match board.fetches.get(share) {
                    Some(fetch) => fetch.download.state == DownloadState::Done,
                    None => board.settled.contains_key(share),
                };
                let lost = file.left_ms.saturating_add(UNKNOWN_MS) < now && !known.contains(&(file.from, *share));
                if here || lost {
                    done.push(id);
                } else {
                    waiting.insert(id, file);
                }
            }
        }
        *lock(&self.post.files) = waiting;
        done
    }

    /// The parcel with something that `from` shared, if there is one for us.
    pub(super) fn left_file(&self, share: &ShareId, from: &Key) -> Option<LeftFile> {
        let files = lock(&self.post.files);
        files.values().find(|file| file.load.share == *share && file.from == *from).cloned()
    }

    /// Fetches something from the mailbox. It goes on where it stopped, whichever way that came.
    pub(super) async fn fetch_left(
        self: Arc<Self>,
        file: LeftFile,
        job: files::Job,
        keep: impl FnOnce(&Arc<earlybird_core::share::Contents>),
    ) -> Result<Vec<String>, Stopped> {
        let mail = self.post.mail.as_ref().context("there is no mailbox")?;
        let (id, load) = (file.key.id, file.load.clone());
        let piece = {
            let (hub, file) = (self.clone(), Arc::new(file));
            move |number| -> files::Coming { Box::pin(hub.clone().piece_of(file.clone(), number)) }
        };
        let missed = files::fetch_run(job, &load, piece, keep).await?;
        lock(&self.post.files).remove(&id);
        if let Err(error) = mail.ask(&Ask::Collected { ids: vec![id] }).await {
            tracing::debug!("the mailbox does not know that we have it: {error:#}");
        }
        Ok(missed)
    }

    async fn piece_of(self: Arc<Self>, file: Arc<LeftFile>, number: u32) -> Result<Vec<u8>> {
        let mail = self.post.mail.as_ref().context("there is no mailbox")?;
        let id = file.key.id;
        let Some(locked) = mail.get(id, number).await? else {
            lock(&self.post.files).remove(&id);
            bail!("it is no longer in the mailbox");
        };
        let opened = spawn_blocking(move || file.key.open_piece(&file.load, number, &locked)).await?;
        if opened.is_err() {
            // Not fetched again and again. It still counts as not collected, and may come from whoever shared it.
            lock(&self.post.files).remove(&id);
            lock(&self.post.spoiled).insert(id);
        }
        opened
    }

    pub(super) fn wake_files(&self) {
        if self.post.mail.is_some() {
            self.post.wake_files.notify_one();
        }
    }

    pub(super) fn note_news(&self) {
        self.news.store(true, Ordering::Relaxed);
    }
}
