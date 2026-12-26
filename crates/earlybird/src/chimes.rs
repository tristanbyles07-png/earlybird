//! The sounds that say who comes, goes and shares their screen in the voice channel we are in.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use anyhow::Result;
use earlybird_core::{Key, Node};
use earlybird_voice::Chime;
use gpui_kit::{Context, Task, Window};

use crate::app::Earlybird;
use crate::voice::OUTPUT;

/// The setting holding how loud they are, in percent.
const VOLUME: &str = "sounds/volume";
pub const VOLUMES: [(u32, &str); 4] = [(0, "Off"), (35, "Quiet"), (65, "Normal"), (100, "Loud")];
const NORMAL: u32 = 65;

/// The same sound is not started again sooner than this, so someone whose connection comes and goes is not a nuisance.
const APART: Duration = Duration::from_millis(1500);

/// The others in our voice channel, and who of them is sharing their screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub people: BTreeSet<Key>,
    pub live: BTreeSet<Key>,
}

impl Room {
    /// What there is to hear about, now that it looks like `now`.
    fn news(&self, now: &Self) -> Vec<Chime> {
        let came = !now.people.is_subset(&self.people);
        let left = !self.people.is_subset(&now.people);
        // Someone who comes in already sharing, as after a lost connection, is only heard coming in.
        let live = now.live.difference(&self.live).any(|who| self.people.contains(who));
        [(left, Chime::Leave), (came, Chime::Join), (live, Chime::Live)]
            .into_iter()
            .filter_map(|(happened, chime)| happened.then_some(chime))
            .collect()
    }
}

/// When each sound was last played.
#[derive(Default)]
struct Played(Vec<(Chime, Instant)>);

pub struct Chimes {
    played: Played,
    /// Those of the sound pack in use, at full volume, in the order of `Chime::ALL`.
    pub sounds: [Option<Vec<f32>>; 3],
    pub loading: Task<()>,
}

impl Default for Chimes {
    fn default() -> Self {
        Self { played: Played::default(), sounds: Default::default(), loading: Task::ready(()) }
    }
}

impl Played {
    /// Whether `chime` may be played at `now`, which counts as playing it.
    fn allow(&mut self, chime: Chime, now: Instant) -> bool {
        self.0.retain(|(_, at)| now.duration_since(*at) < APART);
        let allowed = self.0.iter().all(|(played, _)| *played != chime);
        if allowed {
            self.0.push((chime, now));
        }
        allowed
    }
}

pub fn volume(node: &Node) -> u32 {
    let saved = node.setting(VOLUME).and_then(|v| v.parse().ok());
    saved.filter(|saved| VOLUMES.iter().any(|(volume, _)| volume == saved)).unwrap_or(NORMAL)
}

impl Earlybird {
    /// Who is in the voice channel we are in, besides us.
    pub fn room(&self) -> Room {
        let Some(spot) = self.client.voice() else { return Room::default() };
        Room {
            people: self.client.voice_members(spot.server, spot.channel).into_iter().map(|member| member.key).collect(),
            live: self.client.sharers(spot.server, spot.channel).into_iter().collect(),
        }
    }

    /// Says what has changed in our voice channel since this was last called.
    pub fn notice_room(&mut self) {
        if self.call.is_none() {
            return;
        }
        let now = self.room();
        let Some(call) = &mut self.call else { return };
        let before = std::mem::replace(&mut call.room, now.clone());
        for chime in before.news(&now) {
            self.chime(chime);
        }
    }

    /// Plays a sound, for us alone, unless we have turned them off or do not want to hear anything.
    pub fn chime(&mut self, chime: Chime) {
        if !self.deafened && self.chimes.played.allow(chime, Instant::now()) {
            self.play_chime(chime);
        }
    }

    pub fn play_chime(&self, chime: Chime) {
        self.play_sound_of(chime, self.chimes.sounds.get(chime as usize).cloned().flatten());
    }

    /// Plays `sound`, or Earlybird's own if there is none.
    pub fn play_sound_of(&self, chime: Chime, sound: Option<Vec<f32>>) {
        let (volume, output) = {
            let node = self.client.node();
            (volume(&node), node.setting(OUTPUT).filter(|id| !id.is_empty()))
        };
        if volume == 0 {
            return;
        }
        // Test builds make no sound, and say so instead.
        if cfg!(feature = "driver") {
            let whose = if sound.is_some() { " from the pack" } else { "" };
            eprintln!("chime: {chime:?} at {volume}%{whose}");
        }
        let loudness = volume as f32 / 100.0;
        let sound = match sound {
            Some(mut sound) => {
                sound.iter_mut().for_each(|sample| *sample *= loudness);
                sound
            }
            None => chime.samples(loudness),
        };
        match self.sessions().next() {
            // Along with what is heard anyway, so that it is not taken for something said into the microphone.
            Some(session) => session.chime(sound),
            None if cfg!(feature = "driver") => {}
            None => earlybird_voice::play_alone(sound, output),
        }
    }

    /// Remembers how loud the sounds are to be, and plays one to hear it by.
    pub fn choose_volume(&mut self, volume: u32, window: &mut Window, cx: &mut Context<Self>) {
        let saved: Result<()> = self.client.node().set_setting(VOLUME, &volume.to_string());
        if self.report(saved, window, cx) {
            self.play_chime(Chime::Join);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(people: &[u8], live: &[u8]) -> Room {
        let keys = |who: &[u8]| who.iter().map(|n| [*n; 32]).collect();
        Room { people: keys(people), live: keys(live) }
    }

    #[test]
    fn each_change_has_its_sound() {
        let quiet = room(&[1, 2], &[]);
        assert_eq!(quiet.news(&quiet), []);
        assert_eq!(quiet.news(&room(&[1, 2, 3], &[])), [Chime::Join]);
        assert_eq!(quiet.news(&room(&[1], &[])), [Chime::Leave]);
        assert_eq!(quiet.news(&room(&[1, 2], &[2])), [Chime::Live]);
        // One for each kind, however many people it is about.
        assert_eq!(quiet.news(&room(&[3, 4, 5], &[])), [Chime::Leave, Chime::Join]);
    }

    #[test]
    fn the_rest_is_silent() {
        // Ending a share.
        assert_eq!(room(&[1, 2], &[2]).news(&room(&[1, 2], &[])), []);
        // Coming in while already sharing, and leaving while sharing, are one event each.
        assert_eq!(room(&[1], &[]).news(&room(&[1, 2], &[2])), [Chime::Join]);
        assert_eq!(room(&[1, 2], &[2]).news(&room(&[1], &[])), [Chime::Leave]);
        // A second person going live is news; the first one still being live is not.
        assert_eq!(room(&[1, 2], &[1]).news(&room(&[1, 2], &[1, 2])), [Chime::Live]);
    }

    #[test]
    fn the_same_sound_is_not_repeated_at_once() {
        let (mut played, start) = (Played::default(), Instant::now());
        assert!(played.allow(Chime::Join, start));
        assert!(!played.allow(Chime::Join, start + APART / 2));
        assert!(played.allow(Chime::Leave, start + APART / 2), "another sound may follow");
        assert!(played.allow(Chime::Join, start + APART));
    }
}
