//! Fetching what others share.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use earlybird_core::share::{free_place, free_space};
use earlybird_core::{Key, ShareId, Shared as SharedFiles, now_ms};

use super::Client;
use crate::files::{self, Download, DownloadNow, DownloadState};
use crate::{Command, lock};

/// Where something we share is, for people who are away.
#[derive(Clone, Debug, PartialEq)]
pub enum Away {
    /// On its way to the mailbox for these, and how much of it is there.
    Leaving(Vec<Key>, f32),
    /// All of it waits there for these.
    Waiting(Vec<Key>),
}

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
        self.shared.let_go(&what.id);
        let (id, missed) = (what.id, Vec::new());
        let download = Download { what, from, into, state: DownloadState::Going, missed };
        self.change_downloads(|board| {
            if let Some(mut old) = board.fetches.insert(id, files::Fetch::new(download)) {
                old.stop();
            }
        })
    }

    pub fn downloads(&self) -> Vec<DownloadNow> {
        let board = lock(&self.shared.files);
        board.fetches.keys().filter_map(|id| board.now(id)).collect()
    }

    pub fn download_of(&self, id: &ShareId) -> Option<DownloadNow> {
        lock(&self.shared.files).now(id)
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
        // Not to be fetched by itself after that.
        self.shared.let_go(id);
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

    /// Moves something that came by itself into `folder`. The answer is where it is now.
    pub fn save_kept(&self, id: ShareId, folder: PathBuf) -> async_channel::Receiver<Result<PathBuf>> {
        self.ask(|answer| Command::Save { id, folder, answer })
    }

    /// How things stand with something we share, for those who are away.
    pub fn away_with(&self, id: &ShareId) -> Option<Away> {
        let (lacks, waiting) = {
            let node = self.node();
            let lacks = if node.leaves_mail() { node.lacks_file(id, now_ms()) } else { BTreeSet::new() };
            (lacks, node.file_waits_for(id))
        };
        let away = |who: &Key| !self.is_online(who);
        let lacks: Vec<Key> = {
            let lacks: Vec<Key> = lacks.into_iter().filter(away).collect();
            let board = lock(&self.shared.mail);
            lacks.into_iter().filter(|who| board.takes_file_for(id, who)).collect()
        };
        if !lacks.is_empty() {
            let part = lock(&self.shared.mail).leaving.get(id).copied().unwrap_or(0.);
            return Some(Away::Leaving(lacks, part));
        }
        let waiting: Vec<Key> = waiting.into_iter().filter(away).collect();
        (!waiting.is_empty()).then_some(Away::Waiting(waiting))
    }

    /// Whether files of ours are still on their way to someone, or to the mailbox. They only are while Earlybird runs.
    pub fn is_handing_out(&self) -> bool {
        let lacking = self.node().lacking_files(now_ms());
        !lock(&self.shared.files).sending.is_empty()
            || lacking.keys().any(|id| matches!(self.away_with(id), Some(Away::Leaving(..))))
    }

    /// Who is fetching something we share, right now.
    pub fn fetching_from_us(&self, id: &ShareId) -> Vec<Key> {
        let board = lock(&self.shared.files);
        board.sending.iter().filter(|(share, _)| share == id).map(|(_, who)| *who).collect()
    }
}
