//! Voice: who is where, what they say, and the sounds they play. And what everyone is doing.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use earlybird_core::{Key, PictureId};

use super::Hub;
use crate::guest::together;
use crate::line::DATAGRAMS_WAITING;
use crate::screen::Listing;
use crate::voice::{
    Datagram, PRESENCE_LIFETIME, Presence, STATUS_LIFETIME, VoiceBoard, VoiceSpot, both_members, on_board,
};
use crate::{Said, Update, lock};

/// Nobody gets to play sounds faster than this.
const SOUNDS_APART: Duration = Duration::from_millis(400);

impl Hub {
    /// Tells members of the server we are talking in that we are there, and
    /// anyone we told before who should no longer think so that we are gone.
    pub(super) fn announce(&self) {
        let mine = lock(&self.shared.voice).mine;
        let share = lock(&self.shared.screen).offer.as_ref().map(|offer| offer.share);
        let sharing = mine.zip(share).map(|(spot, share)| encode(&Datagram::Sharing { channel: spot.tag(), share }));
        let peers = lock(&self.peers);
        let mut told = lock(&self.told);
        let now: BTreeSet<Key> = match mine {
            Some(spot) => {
                let node = lock(&self.shared.node);
                peers.keys().filter(|key| together(&node, &self.shared.guests, &spot, key)).copied().collect()
            }
            None => BTreeSet::new(),
        };
        let here = mine.map(|spot| encode(&Datagram::Here(spot)));
        for (key, peer) in peers.iter() {
            // Datagrams can be lost; both of these are repeated or time out.
            if let Some(here) = here.as_ref().filter(|_| now.contains(key)) {
                let _ = peer.connection.send_datagram(here.clone());
                if let Some(sharing) = &sharing {
                    let _ = peer.connection.send_datagram(sharing.clone());
                }
            } else if told.contains(key) {
                let _ = peer.connection.send_datagram(encode(&Datagram::Gone));
            }
        }
        *told = now;
    }

    /// Once a second: leave a channel we may no longer be in, forget people not
    /// heard from, and repeat where we are.
    pub(super) fn check_voice(&self) {
        let mine = lock(&self.shared.voice).mine;
        if let Some(spot) = mine
            && !{
                let node = lock(&self.shared.node);
                // Whoever is in a channel for an event may stay when that is over, but not once it is removed.
                let there = node.server(&spot.server).is_some_and(|s| s.channel(&spot.channel).is_some());
                let visiting = lock(&self.shared.guests)
                    .visiting()
                    .is_some_and(|place| (place.server, place.channel) == (spot.server, spot.channel));
                there && both_members(&node, &spot.server, &self.me) || visiting
            }
        {
            lock(&self.shared.voice).mine = None;
            self.changed();
        }
        let expired = {
            let mut voice = lock(&self.shared.voice);
            let before = voice.others.len();
            voice.others.retain(|_, p| p.heard.elapsed() < PRESENCE_LIFETIME);
            voice.others.len() != before
        };
        if expired {
            self.changed();
        }
        self.check_guests();
        self.check_lines();
        self.check_screens();
        self.announce();
    }

    /// Once a second: how well our voice gets to those who hear it.
    fn check_lines(&self) {
        let peers = lock(&self.peers);
        let mut voice = lock(&self.shared.voice);
        let VoiceBoard { mine, others, lines, .. } = &mut *voice;
        let listens = |key: &Key| {
            mine.as_ref().is_some_and(|mine| others.get(key).is_some_and(|other| other.spot.same_channel(mine)))
        };
        lines.retain(|key, _| listens(key));
        for (key, peer) in peers.iter().filter(|(key, _)| listens(key)) {
            let stats = peer.connection.stats();
            let waiting = DATAGRAMS_WAITING.saturating_sub(peer.connection.datagram_send_buffer_space());
            lines.entry(*key).or_default().judge((stats.sent_packets, stats.lost_packets), waiting);
        }
    }

    pub(super) fn on_datagram(&self, from: Key, bytes: &[u8]) {
        let Ok(datagram) = postcard::from_bytes::<Datagram>(bytes) else { return };
        match datagram {
            Datagram::Here(spot) => {
                if !together(&lock(&self.shared.node), &self.shared.guests, &spot, &from) {
                    return;
                }
                let presence = Presence { spot, heard: Instant::now() };
                let (before, mine) = {
                    let mut voice = lock(&self.shared.voice);
                    (voice.others.insert(from, presence), voice.mine)
                };
                if before.as_ref().is_none_or(|p| p.spot != spot) {
                    self.changed();
                }
                if before.is_none_or(|p| !p.spot.same_channel(&spot)) && mine.is_some_and(|m| m.same_channel(&spot)) {
                    self.pass_on_put_out(&from);
                }
            }
            Datagram::Gone => {
                if lock(&self.shared.voice).others.remove(&from).is_some() {
                    self.changed();
                }
            }
            Datagram::Audio { channel, number, packet } => {
                let Some(spot) = self.listening_to(&from, channel) else { return };
                if together(&lock(&self.shared.node), &self.shared.guests, &spot, &from) {
                    let _ = self.heard.try_send((from, number, packet));
                }
            }
            Datagram::Status(status) => {
                if !lock(&self.shared.node).people().contains(&from) {
                    return;
                }
                let status = status.tidy();
                let before = lock(&self.shared.status).others.insert(from, (status.clone(), Instant::now()));
                if before.map(|(status, _)| status).unwrap_or_default() != status {
                    self.changed();
                }
            }
            Datagram::Mood(mood) => {
                if !lock(&self.shared.node).people().contains(&from) {
                    return;
                }
                let before = lock(&self.shared.status).moods.insert(from, (mood, Instant::now()));
                if before.map(|(mood, _)| mood).unwrap_or_default() != mood {
                    self.changed();
                }
            }
            Datagram::Sound { channel, sound, number } => {
                let Some(spot) = self.listening_to(&from, channel) else { return };
                let node = lock(&self.shared.node);
                if together(&node, &self.shared.guests, &spot, &from) && on_board(&node, &spot.server, &sound) {
                    drop(node);
                    self.play_sound(from, sound, number);
                }
            }
            Datagram::Sharing { channel, share } => {
                // Only from someone known to be in voice, which took membership.
                if !lock(&self.shared.voice).others.contains_key(&from) {
                    return;
                }
                let listing = Listing { share, channel, heard: Instant::now() };
                let before = lock(&self.shared.screen).listings.insert(from, listing);
                if before.is_none_or(|b| (b.share, b.channel) != (share, channel)) {
                    self.changed();
                }
            }
            Datagram::ShareOver => {
                let mut screen = lock(&self.shared.screen);
                let listed = screen.listings.remove(&from).is_some();
                if screen.watching.as_ref().is_some_and(|w| w.from == from) {
                    screen.watching = None;
                }
                drop(screen);
                if listed {
                    self.changed();
                }
            }
            Datagram::Watch { share, arrived, key_wanted } => self.on_watch(from, share, arrived, key_wanted),
            Datagram::Unwatch => {
                let removed = lock(&self.shared.screen).offer.as_mut().and_then(|o| o.watchers.remove(&from));
                if removed.is_some() {
                    self.changed();
                }
            }
            Datagram::ShareAudio { share, number, packet } => {
                let watching = lock(&self.shared.screen).watching.as_ref().map(|w| (w.from, w.share));
                if watching == Some((from, share)) {
                    let _ = self.share_heard.try_send((number, packet));
                }
            }
        }
    }

    pub(super) fn send_to(&self, key: Key, datagram: &Datagram) {
        if let Some(peer) = lock(&self.peers).get(&key) {
            let _ = peer.connection.send_datagram(encode(datagram));
        }
    }

    /// Sends to everyone we told we are in voice.
    pub(super) fn tell_voice(&self, datagram: &Datagram) {
        let peers = lock(&self.peers);
        let datagram = encode(datagram);
        for key in lock(&self.told).iter() {
            if let Some(peer) = peers.get(key) {
                let _ = peer.connection.send_datagram(datagram.clone());
            }
        }
    }

    /// Our own place in voice, if `from` is in the same channel.
    fn listening_to(&self, from: &Key, channel: [u8; 8]) -> Option<VoiceSpot> {
        let voice = lock(&self.shared.voice);
        let mine = voice.mine?;
        let theirs = voice.others.get(from)?.spot;
        (mine.tag() == channel && mine.same_channel(&theirs)).then_some(mine)
    }

    /// Tells everyone connected what we are doing. Those who come later hear it the next time.
    pub(super) fn tell_status(&self) {
        let (status, mood) = {
            let board = lock(&self.shared.status);
            (encode(&Datagram::Status(board.mine.clone())), encode(&Datagram::Mood(board.mood)))
        };
        let peers = lock(&self.peers);
        let known = lock(&self.shared.node).people();
        for (_, peer) in peers.iter().filter(|(key, _)| known.contains(*key)) {
            let _ = peer.connection.send_datagram(status.clone());
            let _ = peer.connection.send_datagram(mood.clone());
        }
    }

    pub(super) fn forget_statuses(&self) {
        let mut board = lock(&self.shared.status);
        let before = board.others.len() + board.moods.len();
        board.others.retain(|_, (_, heard)| heard.elapsed() < STATUS_LIFETIME);
        board.moods.retain(|_, (_, heard)| heard.elapsed() < STATUS_LIFETIME);
        let changed = board.others.len() + board.moods.len() != before;
        drop(board);
        if changed {
            self.changed();
        }
    }

    /// Has a soundboard sound played here, unless it is one we were already told of or too soon after their last.
    fn play_sound(&self, from: Key, sound: PictureId, number: u32) -> bool {
        let last = &mut lock(&self.shared.voice).sounds;
        if last.get(&from).is_some_and(|(before, at)| *before == number || at.elapsed() < SOUNDS_APART) {
            return false;
        }
        last.insert(from, (number, Instant::now()));
        let _ = self.updates.try_send(Update::Sound(sound));
        true
    }

    /// Plays a soundboard sound to our channel, ourselves included.
    pub(super) async fn send_sound(self: Arc<Self>, sound: PictureId) {
        let mut number = [0; 4];
        let Some(spot) = lock(&self.shared.voice).mine else { return };
        if getrandom::fill(&mut number).is_err() {
            return;
        }
        let number = u32::from_le_bytes(number);
        if !self.play_sound(self.me, sound, number) {
            return;
        }
        let datagram = Datagram::Sound { channel: spot.tag(), sound, number };
        for _ in 0..3 {
            self.tell_voice(&datagram);
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }

    /// Sends our audio to everyone in the same channel who can hear.
    pub(super) fn send_audio(&self, (number, packet, light): Said) {
        let (spot, listeners) = {
            let voice = lock(&self.shared.voice);
            let Some(mine) = voice.mine else { return };
            let weak = |key| voice.lines.get(key).is_some_and(|line| line.weak);
            let listeners: Vec<(Key, bool)> = voice
                .others
                .iter()
                .filter(|(_, p)| p.spot.same_channel(&mine) && !p.spot.deafened)
                .map(|(key, _)| (*key, weak(key)))
                .collect();
            (mine, listeners)
        };
        let ready = |packet| encode(&Datagram::Audio { channel: spot.tag(), number, packet });
        let light = light.map(ready);
        let full = ready(packet);
        let peers = lock(&self.peers);
        let node = lock(&self.shared.node);
        for (key, weak) in listeners {
            if together(&node, &self.shared.guests, &spot, &key)
                && let Some(peer) = peers.get(&key)
            {
                // Lost audio is filled in at the other end.
                let datagram = if weak { light.as_ref().unwrap_or(&full) } else { &full };
                let _ = peer.connection.send_datagram(datagram.clone());
            }
        }
    }
}

pub(super) fn encode(datagram: &Datagram) -> Bytes {
    postcard::to_stdvec(datagram).map(Bytes::from).unwrap_or_default()
}
