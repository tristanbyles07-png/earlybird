//! Files that come by themselves: small ones that friends share lately, into a folder of our own, until they are saved
//! somewhere or make room for others.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Context, Result};
use earlybird_core::share::{free_place, free_space};
use earlybird_core::{ShareId, now_ms};

use super::Hub;
use crate::files::{Download, DownloadState, Fetch, Kept, part_of};
use crate::{Shared, Update, lock};

/// What they may take, all together.
const ROOM: u64 = 5_000_000_000;
/// What stays free on the disk.
const SPARE: u64 = 1_000_000_000;
/// How long to remember what is not to be fetched again. By then it is too old to come by itself.
const REMEMBERED_MS: u64 = 31 * 24 * 60 * 60 * 1000;

impl Hub {
    /// Starts fetching what is new, and drops what was taken back. Once a second, if something happened.
    pub(super) fn mind_files(&self) {
        if !self.news.swap(false, Ordering::Relaxed) {
            return;
        }
        let now = now_ms();
        let places: Vec<(ShareId, Kept)> =
            lock(&self.shared.files).kept.iter().map(|(id, kept)| (*id, kept.clone())).collect();
        let (cards, gone) = {
            let node = lock(&self.shared.node);
            let gone = places.into_iter().filter(|(id, kept)| !node.card_stands(&kept.place, &kept.message, id));
            let gone: Vec<ShareId> = gone.map(|(id, _)| id).collect();
            (if node.fetches_files() { node.recent_cards(now) } else { Vec::new() }, gone)
        };
        let mut changed = !gone.is_empty();
        for id in gone {
            self.shared.let_go(&id);
        }
        for card in cards.into_iter().filter(|card| card.by_itself) {
            let id = card.what.id;
            {
                let board = lock(&self.shared.files);
                if board.fetches.contains_key(&id) || board.settled.contains_key(&id) {
                    continue;
                }
            }
            if !self.make_room(card.what.bytes) {
                break;
            }
            let into = self.shared.place_for(&id).join(&card.what.name);
            if let Err(error) = fs::create_dir_all(self.shared.place_for(&id)) {
                tracing::warn!("no place for a file: {error:#}");
                break;
            }
            let state = DownloadState::Going;
            let kept = Kept { place: card.place, message: card.message, at: now };
            let download = Download { what: card.what, from: card.from, into, state, missed: Vec::new() };
            let mut board = lock(&self.shared.files);
            board.fetches.insert(id, Fetch::new(download));
            board.kept.insert(id, kept);
            changed = true;
        }
        if changed {
            lock(&self.shared.files).settled.retain(|_, at| at.saturating_add(REMEMBERED_MS) > now);
            self.shared.note_files();
            let _ = self.updates.try_send(Update::Files);
        }
    }

    /// Drops the oldest of those that are here, so that this much more fits. Returns whether it does.
    fn make_room(&self, bytes: u64) -> bool {
        let Some(oldest) = lock(&self.shared.files).in_the_way(bytes, ROOM) else { return false };
        oldest.iter().for_each(|id| self.shared.let_go(id));
        let free = fs::create_dir_all(&self.shared.files_dir)
            .map_err(anyhow::Error::from)
            .and_then(|()| free_space(&self.shared.files_dir));
        free.is_ok_and(|free| free > bytes + SPARE)
    }

    /// Moves something that came by itself to a folder of the person's choice.
    pub(super) async fn save(self: Arc<Self>, id: ShareId, folder: PathBuf) -> Result<PathBuf> {
        let (mut download, busy) = {
            let board = lock(&self.shared.files);
            let fetch = board
                .fetches
                .get(&id)
                .filter(|fetch| board.kept.contains_key(&id) && fetch.download.state == DownloadState::Done);
            let fetch = fetch.context("it is not here any more")?;
            (fetch.download.clone(), fetch.busy.clone())
        };
        let still = busy.lock_owned().await;
        let into = tokio::task::spawn_blocking({
            let (what, at) = (download.what.clone(), download.into.clone());
            move || {
                let into = free_place(&folder, &what.name, what.folder)?;
                move_to(&at, &into).with_context(|| format!("cannot save it in {}", folder.display()))?;
                anyhow::Ok(into)
            }
        })
        .await??;
        download.into = into.clone();
        {
            let mut board = lock(&self.shared.files);
            board.kept.remove(&id);
            board.settled.insert(id, now_ms());
            board.fetches.insert(id, Fetch::new(download));
        }
        self.shared.note_files();
        drop(still);
        let _ = fs::remove_dir(self.shared.place_for(&id));
        let _ = self.updates.try_send(Update::Files);
        Ok(into)
    }
}

impl Shared {
    /// Each has a folder to itself, as two can have the same name.
    pub fn place_for(&self, id: &ShareId) -> PathBuf {
        self.files_dir.join(data_encoding::HEXLOWER.encode(&id[..8]))
    }

    /// Drops something that came by itself, or is about to, and does not fetch it again unless asked.
    pub fn let_go(&self, id: &ShareId) {
        let mut board = lock(&self.files);
        board.settled.insert(*id, now_ms());
        if board.kept.remove(id).is_none() {
            return;
        }
        let Some(mut fetch) = board.fetches.remove(id) else { return };
        drop(board);
        fetch.stop();
        let place = self.place_for(id);
        // Whatever still writes there ends first.
        std::thread::spawn(move || {
            let _still = fetch.busy.blocking_lock();
            let _ = fs::remove_dir_all(place);
        });
    }

    /// Writes down which files came by themselves, and which downloads there are.
    pub fn note_files(&self) {
        let result = self.save_kept().and_then(|()| self.save_downloads());
        if let Err(error) = result {
            tracing::warn!("cannot note down the files: {error:#}");
        }
    }

    fn save_kept(&self) -> Result<()> {
        let kept = postcard::to_stdvec(&lock(&self.files).stored_kept())?;
        lock(&self.node).set_kept_files(&kept)
    }

    /// Clears away what nobody knows of any more, as after a power cut.
    pub fn tidy_files(&self) {
        let ours: BTreeSet<PathBuf> = lock(&self.files).kept.keys().map(|id| self.place_for(id)).collect();
        for one in fs::read_dir(&self.files_dir).into_iter().flatten().flatten() {
            let named = one.file_name().to_string_lossy().chars().all(|c| c.is_ascii_hexdigit());
            if named && !ours.contains(&one.path()) {
                let _ = fs::remove_dir_all(one.path());
            }
        }
    }
}

/// Moves a file or folder, also to another disk.
fn move_to(from: &Path, to: &Path) -> Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if from.is_dir() {
        let copied = copy_folder(from, to);
        if copied.is_err() {
            let _ = fs::remove_dir_all(to);
        }
        copied?;
        fs::remove_dir_all(from)?;
    } else {
        // It only gets its own name once it is whole.
        let part = part_of(to);
        let copied = fs::copy(from, &part).and_then(|_| fs::rename(&part, to));
        if copied.is_err() {
            let _ = fs::remove_file(&part);
        }
        copied?;
        fs::remove_file(from)?;
    }
    Ok(())
}

fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir(to)?;
    for one in fs::read_dir(from)? {
        let one = one?;
        let into = to.join(one.file_name());
        if one.file_type()?.is_dir() {
            copy_folder(&one.path(), &into)?;
        } else {
            fs::copy(one.path(), into)?;
        }
    }
    Ok(())
}
