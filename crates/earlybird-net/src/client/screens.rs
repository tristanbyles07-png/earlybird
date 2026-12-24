//! Sharing our screen in a call, and watching theirs.

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use earlybird_core::{EventId, Key, ServerId, VideoFrame};

use super::Client;
use crate::screen::{self, Ask};
use crate::{Command, lock};

impl Client {
    /// Offers our screen to the voice channel we are in. `pictures`, of `bitrate` bits a second at most, go to whoever
    /// watches. `ask` is called when they need something else.
    pub fn start_sharing(
        &self,
        pictures: async_channel::Receiver<Arc<VideoFrame>>,
        bitrate: u32,
        ask: impl Fn(Ask) + Send + Sync + 'static,
    ) -> Result<()> {
        ensure!(self.voice().is_some(), "join a voice channel first");
        let mut id = [0; 4];
        getrandom::fill(&mut id).context("no random numbers")?;
        let share = u32::from_le_bytes(id);
        lock(&self.shared.screen).offer = Some(screen::Offer::new(share, bitrate, Arc::new(ask)));
        self.send(Command::Share { share, pictures });
        self.send(Command::Voice);
        Ok(())
    }

    pub fn stop_sharing(&self) {
        if lock(&self.shared.screen).offer.take().is_some() {
            self.send(Command::ShareOver);
        }
    }

    pub fn sharing(&self) -> bool {
        lock(&self.shared.screen).offer.is_some()
    }

    /// How many are watching our screen, and the part of the packets to them lost over the last second.
    pub fn watchers(&self) -> (usize, f32) {
        lock(&self.shared.screen).offer.as_ref().map_or((0, 0.0), |offer| (offer.watchers.len(), offer.loss))
    }

    /// Who in a voice channel is sharing their screen.
    pub fn sharers(&self, server: ServerId, channel: EventId) -> Vec<Key> {
        let members = self.voice_members(server, channel);
        let screen = lock(&self.shared.screen);
        members
            .into_iter()
            .map(|member| member.key)
            .filter(|key| screen.listings.get(key).is_some_and(|listing| listing.channel == channel[..8]))
            .collect()
    }

    /// Watches the screen of someone in our voice channel. Their pictures arrive on the returned channel, which closes
    /// when their share ends.
    pub fn watch(&self, key: Key) -> Result<async_channel::Receiver<Arc<VideoFrame>>> {
        let spot = self.voice().context("join their voice channel first")?;
        ensure!(self.sharers(spot.server, spot.channel).contains(&key), "they are not sharing their screen");
        self.stop_watching();
        // Sound left over from another screen is not this one's.
        while self.network.share_heard.try_recv().is_ok() {}
        let (sender, pictures) = async_channel::bounded(64);
        {
            let mut screen = lock(&self.shared.screen);
            let share = screen.listings.get(&key).context("they stopped sharing")?.share;
            screen.watching = Some(screen::Watching::new(key, share, sender));
        }
        self.send(Command::Watching);
        Ok(pictures)
    }

    pub fn stop_watching(&self) {
        let watching = lock(&self.shared.screen).watching.take();
        if let Some(watching) = watching {
            self.send(Command::Unwatch(watching.from));
        }
    }

    /// For whoever shows the screen we are watching to call when a picture was damaged: asks for one to start from again.
    pub fn picture_lost(&self) -> impl Fn() + Send + Sync + 'static {
        let shared = self.shared.clone();
        move || {
            if let Some(watching) = &mut lock(&shared.screen).watching {
                watching.lose();
            }
        }
    }

    /// Whose screen we are watching.
    pub fn watching(&self) -> Option<Key> {
        lock(&self.shared.screen).watching.as_ref().map(|watching| watching.from)
    }

    /// Sound from the screen we are watching: (number, packet).
    pub fn share_heard(&self) -> async_channel::Receiver<(u32, Vec<u8>)> {
        self.network.share_heard.clone()
    }

    /// Takes our shared screen's sound to those watching it: (number, packet).
    pub fn share_said(&self) -> async_channel::Sender<(u32, Vec<u8>)> {
        self.network.share_said.clone()
    }
}
