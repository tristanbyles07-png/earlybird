//! Fetching what others share.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use earlybird_core::share::{free_place, free_space};
use earlybird_core::{Key, ShareId, Shared as SharedFiles};

use super::Client;
use crate::files::{self, Download, DownloadNow, DownloadState};
use crate::{Command, lock};

impl Client {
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
}
