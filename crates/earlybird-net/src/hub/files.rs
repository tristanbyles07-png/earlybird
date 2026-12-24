//! Fetching pictures, and the files that people share, and sending ours.

use std::sync::Arc;
use std::time::{Duration, Instant};

use earlybird_core::share::Contents;
use earlybird_core::{Key, PictureId, ShareId};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::sync::OwnedSemaphorePermit;

use super::file_mail::LeftFile;
use super::{Hub, MAX_FETCHING};
use crate::files::{self, DownloadState, Stopped};
use crate::{Shared, Update, lock, picture};

/// Most pictures fetched at once.
const MAX_FETCHES: usize = 3;

/// How something shared gets here.
enum Way {
    Straight(Connection),
    Mailbox(LeftFile),
}

impl Hub {
    /// Asks for the pictures we lack, of those who are online and may have them.
    pub(super) fn fetch_pictures(self: &Arc<Self>) {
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
    pub(super) fn fetch_files(self: &Arc<Self>) {
        let peers = lock(&self.peers);
        let mut board = lock(&self.shared.files);
        let mut running = board.fetches.values().filter(|fetch| fetch.run.is_some()).count();
        let due: Vec<_> =
            board.fetches.iter().filter(|(_, f)| f.is_due()).map(|(id, f)| (*id, f.download.from)).collect();
        for (id, from) in due {
            if running >= MAX_FETCHING {
                break;
            }
            let way = match peers.get(&from) {
                Some(peer) => Way::Straight(peer.connection.clone()),
                None => match self.left_file(&id, &from) {
                    Some(file) => Way::Mailbox(file),
                    None => continue,
                },
            };
            running += 1;
            board.runs += 1;
            let number = board.runs;
            let run = tokio::spawn(self.clone().fetch_one(id, number, way));
            if let Some(fetch) = board.fetches.get_mut(&id) {
                fetch.run = Some((number, run.abort_handle()));
            }
        }
    }

    async fn fetch_one(self: Arc<Self>, id: ShareId, number: u64, way: Way) {
        // Unless it was stopped in the meantime.
        let mine = |fetch: &&mut files::Fetch| fetch.run.as_ref().is_some_and(|(run, _)| *run == number);
        let job = lock(&self.shared.files).fetches.get_mut(&id).filter(mine).map(|fetch| fetch.job());
        let Some(job) = job else { return };
        let keep = |contents: &Arc<Contents>| {
            if let Some(fetch) = lock(&self.shared.files).fetches.get_mut(&id) {
                fetch.contents = Some(contents.clone());
            }
        };
        let result = match way {
            Way::Straight(connection) => files::fetch(connection, job, keep).await,
            Way::Mailbox(file) => self.clone().fetch_left(file, job, keep).await,
        };
        {
            let mut board = lock(&self.shared.files);
            let by_itself = board.kept.contains_key(&id);
            let Some(fetch) = board.fetches.get_mut(&id).filter(mine) else { return };
            fetch.stop();
            match result {
                Ok(missed) => {
                    (fetch.download.state, fetch.download.missed) = (DownloadState::Done, missed);
                    fetch.contents = None;
                    // The one file there was had changed.
                    let nothing = by_itself && !fetch.download.into.exists();
                    drop(board);
                    if nothing {
                        self.shared.let_go(&id);
                    }
                }
                // Nobody asked for it, so nobody needs to know.
                Err(Stopped::Failed(why)) if by_itself => {
                    tracing::debug!("something did not come by itself: {why}");
                    drop(board);
                    self.shared.let_go(&id);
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
        self.shared.note_files();
        let _ = self.updates.try_send(Update::Files);
    }

    /// Answers someone who asks for a folder or file we share.
    pub(super) async fn send_files(
        self: Arc<Self>,
        to: Key,
        send: SendStream,
        mut recv: RecvStream,
        _permit: OwnedSemaphorePermit,
    ) {
        let Ok(id) = picture::read_request(&mut recv).await else { return };
        let _sending = Sending::new(&self.shared, id, to);
        let root = || lock(&self.shared.node).share_for(&to, &id);
        let list = || lock(&self.shared.node).share_contents(&id);
        match files::serve(send, &mut recv, root, list).await {
            Ok(true) => {
                let noted = lock(&self.shared.node).has_file(&id, to);
                if let Err(error) = noted {
                    tracing::warn!("cannot note down who has a file: {error:#}");
                }
                self.wake_files();
            }
            Ok(false) => {}
            Err(error) => tracing::debug!("stopped sending a share: {error:#}"),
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
