//! Sending our screen to whoever watches, and watching theirs.

use std::sync::Arc;

use earlybird_core::{Key, VideoFrame};
use iroh::endpoint::{PathList, RecvStream};

use super::Hub;
use super::calls::encode;
use crate::guest::together;
use crate::lock;
use crate::screen::{Watcher, read_header, read_picture, write_pictures};
use crate::voice::{Datagram, PRESENCE_LIFETIME};

impl Hub {
    /// Once a second: end sharing and watching outside voice, forget shares and watchers not heard from, and measure
    /// how much is being lost on the way to watchers.
    pub(super) fn check_screens(&self) {
        let in_voice = lock(&self.shared.voice).mine.is_some();
        let peers = lock(&self.peers);
        let mut screen = lock(&self.shared.screen);
        let mut changed = false;
        if !in_voice {
            changed |= screen.offer.take().is_some() | screen.watching.take().is_some();
        }
        let listed = screen.listings.len();
        screen.listings.retain(|_, listing| listing.heard.elapsed() < PRESENCE_LIFETIME);
        changed |= screen.listings.len() != listed;
        if let Some(watching) = &screen.watching
            && !screen.listings.contains_key(&watching.from)
        {
            screen.watching = None;
            changed = true;
        }
        if let Some(offer) = &mut screen.offer {
            let watching = offer.watchers.len();
            offer.watchers.retain(|_, watcher| watcher.heard.elapsed() < PRESENCE_LIFETIME);
            changed |= offer.watchers.len() != watching;
            let (mut sent, mut lost) = (0, 0);
            for (key, watcher) in &mut offer.watchers {
                let Some(peer) = peers.get(key) else { continue };
                let stats = peer.connection.stats();
                let now = (stats.sent_packets, stats.lost_packets);
                let before = std::mem::replace(&mut watcher.packets, now);
                if before.0 > 0 {
                    sent += now.0.saturating_sub(before.0);
                    lost += now.1.saturating_sub(before.1);
                }
            }
            offer.loss = if sent == 0 { 0.0 } else { lost as f32 / sent as f32 };
        }
        if changed {
            self.changed();
        }
    }

    /// Several times a second: asks for smaller pictures of our screen if those watching cannot keep up, or larger ones.
    pub(super) fn adapt_screen(&self) {
        let peers = lock(&self.peers);
        if let Some(offer) = &mut lock(&self.shared.screen).offer {
            offer.adapt(|key| {
                let paths = peers.get(key).map(|peer| peer.connection.paths());
                let in_use = |paths: PathList<'_>| paths.iter().find(|path| path.is_selected()).map(|path| path.rtt());
                paths.and_then(in_use).unwrap_or_default()
            });
        }
    }

    /// Someone wants our screen, or says how it is arriving. Only those in our voice channel get it.
    pub(super) fn on_watch(&self, from: Key, share: u32, arrived: u32, key_wanted: bool) {
        let spot = {
            let voice = lock(&self.shared.voice);
            let Some(mine) = voice.mine else { return };
            if !voice.others.get(&from).is_some_and(|p| p.spot.same_channel(&mine)) {
                return;
            }
            mine
        };
        if !together(&lock(&self.shared.node), &self.shared.guests, &spot, &from) {
            return;
        }
        let Some(connection) = lock(&self.peers).get(&from).map(|p| p.connection.clone()) else { return };
        let mut screen = lock(&self.shared.screen);
        let Some(offer) = screen.offer.as_mut().filter(|offer| offer.share == share) else { return };
        let mut new = false;
        let watcher = offer.watchers.entry(from).or_insert_with(|| {
            let (watcher, pictures) = Watcher::new();
            tokio::spawn(async move {
                if let Err(error) = write_pictures(connection, share, pictures).await {
                    tracing::debug!("stopped sending a screen: {error:#}");
                }
            });
            new = true;
            watcher
        });
        watcher.report(arrived, key_wanted);
        drop(screen);
        if new {
            self.changed();
        }
    }

    /// Passes our share's pictures to those watching, until it ends.
    pub(super) async fn send_pictures(self: Arc<Self>, share: u32, pictures: async_channel::Receiver<Arc<VideoFrame>>) {
        while let Ok(picture) = pictures.recv().await {
            match lock(&self.shared.screen).offer.as_mut() {
                Some(offer) if offer.share == share => offer.send(&picture),
                _ => break,
            }
        }
    }

    /// Reads a screen someone sends, if it is the one we asked for.
    pub(super) async fn receive_screen(self: Arc<Self>, from: Key, mut stream: RecvStream) {
        let Ok(share) = read_header(&mut stream).await else { return };
        match lock(&self.shared.screen).watching.as_mut() {
            Some(watching) if (watching.from, watching.share) == (from, share) => watching.restart(),
            // Dropping the stream tells them to stop.
            _ => return,
        }
        while let Ok(picture) = read_picture(&mut stream).await {
            match lock(&self.shared.screen).watching.as_mut() {
                Some(watching) if (watching.from, watching.share) == (from, share) => watching.deliver(picture),
                _ => break,
            }
        }
    }

    /// Says we are watching, and how much has arrived.
    pub(super) fn send_watch(&self) {
        let (from, datagram) = {
            let mut screen = lock(&self.shared.screen);
            let Some(watching) = screen.watching.as_mut() else { return };
            let key_wanted = watching.key_wanted();
            let datagram = Datagram::Watch { share: watching.share, arrived: watching.arrived, key_wanted };
            (watching.from, datagram)
        };
        self.send_to(from, &datagram);
    }

    /// Sends our shared screen's sound to those watching it.
    pub(super) fn send_share_audio(&self, number: u32, packet: Vec<u8>) {
        let (share, watchers) = {
            let screen = lock(&self.shared.screen);
            let Some(offer) = &screen.offer else { return };
            (offer.share, offer.watchers.keys().copied().collect::<Vec<_>>())
        };
        let datagram = encode(&Datagram::ShareAudio { share, number, packet });
        let peers = lock(&self.peers);
        for key in watchers {
            if let Some(peer) = peers.get(&key) {
                let _ = peer.connection.send_datagram(datagram.clone());
            }
        }
    }
}
