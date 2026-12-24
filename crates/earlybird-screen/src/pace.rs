//! How fast and how sharp to send: what was chosen, or less while a connection or this computer cannot keep up with it.

use crate::share::{Quality, ShareSettings};

/// Why a share is sent at less than was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eased {
    /// Someone watching has a slow connection.
    Connection,
    /// The processor makes the pictures, and cannot make them any faster.
    Computer,
}

pub(crate) struct Pace {
    /// What was chosen, and what to fall back to: each is about half the work of the one before.
    ladder: Vec<ShareSettings>,
    at: usize,
    /// Bits a second that the connections carry, and what they would be at most.
    carried: u32,
    full: u32,
    /// Half the pictures, so that each of them stays sharp.
    halved: bool,
    /// Seconds in a row of too much work, and of little.
    strained: u32,
    easy: u32,
    /// How many of the latter it takes to try more: longer each time that was too much.
    needed: u32,
    /// Seconds since that was last tried.
    tried: u32,
}

impl Pace {
    /// The part of the time that making pictures may take.
    const MOST_WORK: f32 = 0.85;
    /// What it may come to after a step back up.
    const ROOM: f32 = 0.6;
    const TRY_AFTER: u32 = 15;
    const LONGEST: u32 = 240;

    pub fn new(chosen: ShareSettings) -> Self {
        let mut ladder = vec![chosen];
        if chosen.fps > 30 {
            ladder.push(ShareSettings { fps: 30, ..chosen });
        }
        let lower = Quality::ALL.into_iter().rev().filter(|quality| *quality < chosen.quality);
        ladder.extend(lower.map(|quality| ShareSettings { fps: chosen.fps.min(30), quality }));
        let full = chosen.quality.bitrate(chosen.fps);
        let (needed, tried) = (Self::TRY_AFTER, u32::MAX);
        Self { ladder, at: 0, carried: full, full, halved: false, strained: 0, easy: 0, needed, tried }
    }

    pub fn settings(&self) -> ShareSettings {
        let step = self.ladder[self.at];
        ShareSettings { fps: if self.halved { step.fps.min(30) } else { step.fps }, ..step }
    }

    pub fn bitrate(&self) -> u32 {
        let settings = self.settings();
        self.carried.min(settings.quality.bitrate(settings.fps))
    }

    pub fn eased(&self) -> Option<Eased> {
        match () {
            () if self.at > 0 => Some(Eased::Computer),
            () if self.carried < self.full => Some(Eased::Connection),
            () => None,
        }
    }

    /// The connections carry this many bits a second.
    pub fn carry(&mut self, bitrate: u32) {
        self.carried = bitrate.min(self.full);
        // Not back and forth around one point.
        let enough = if self.halved { self.full / 10 * 7 } else { self.full / 2 };
        self.halved = self.carried < enough;
    }

    /// Once a second: the part of the time each picture had that went into making it.
    pub fn worked(&mut self, load: f32) {
        self.tried = self.tried.saturating_add(1);
        self.strained = if load > Self::MOST_WORK { self.strained + 1 } else { 0 };
        let above = self.at.checked_sub(1).map(|above| self.ladder[above]);
        let fits = above.is_some_and(|above| load * work(above) / work(self.settings()) < Self::ROOM);
        self.easy = if fits { self.easy + 1 } else { 0 };
        if self.strained >= 2 && self.at + 1 < self.ladder.len() {
            let failed = self.tried <= self.needed;
            self.needed = if failed { (self.needed * 2).min(Self::LONGEST) } else { Self::TRY_AFTER };
            (self.at, self.strained, self.easy, self.tried) = (self.at + 1, 0, 0, u32::MAX);
        } else if self.easy >= self.needed {
            (self.at, self.strained, self.easy, self.tried) = (self.at - 1, 0, 0, 0);
        }
    }
}

/// Points a second to work through.
fn work(settings: ShareSettings) -> f32 {
    let lines = settings.quality.lines() as f32;
    lines * lines * settings.fps as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHOSEN: ShareSettings = ShareSettings { fps: 60, quality: Quality::P1440 };

    #[test]
    fn a_slow_connection_gets_fewer_bits_and_then_fewer_pictures() {
        let mut pace = Pace::new(CHOSEN);
        assert_eq!((pace.settings(), pace.bitrate(), pace.eased()), (CHOSEN, 14_000_000, None));
        pace.carry(9_000_000);
        assert_eq!((pace.settings(), pace.bitrate(), pace.eased()), (CHOSEN, 9_000_000, Some(Eased::Connection)));
        pace.carry(6_000_000);
        assert_eq!((pace.settings().fps, pace.settings().quality, pace.bitrate()), (30, Quality::P1440, 6_000_000));
        // A little more is not enough to go back.
        pace.carry(8_000_000);
        assert_eq!(pace.settings().fps, 30);
        pace.carry(20_000_000);
        assert_eq!((pace.settings(), pace.bitrate(), pace.eased()), (CHOSEN, 14_000_000, None));
    }

    #[test]
    fn a_slow_computer_steps_down_until_it_keeps_up() {
        let mut pace = Pace::new(CHOSEN);
        // It manages 1080p at 30, and no more.
        let able = work(ShareSettings { fps: 30, quality: Quality::P1080 }) / 0.7;
        let second = |pace: &mut Pace| pace.worked(work(pace.settings()) / able);
        second(&mut pace);
        assert_eq!(pace.settings(), CHOSEN, "one busy second is not enough");
        (0..60).for_each(|_| second(&mut pace));
        assert_eq!(pace.settings(), ShareSettings { fps: 30, quality: Quality::P1080 });
        assert_eq!((pace.bitrate(), pace.eased()), (6_000_000, Some(Eased::Computer)));
        // What kept it busy ends.
        (0..Pace::TRY_AFTER * 2).for_each(|_| pace.worked(0.05));
        assert_eq!((pace.settings(), pace.eased()), (CHOSEN, None));
    }

    #[test]
    fn it_waits_longer_after_each_failed_try() {
        let mut pace = Pace::new(ShareSettings { fps: 60, quality: Quality::P720 });
        let mut tries = Vec::new();
        for second in 0..600 {
            let before = pace.settings().fps;
            // Looks easy at 30, and never is at 60.
            pace.worked(if before == 60 { 1.2 } else { 0.1 });
            if pace.settings().fps > before {
                tries.push(second);
            }
        }
        let gaps: Vec<_> = tries.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert_eq!(gaps, [32, 62, 122, 242], "{tries:?}");
    }

    #[test]
    fn the_least_there_is_stays() {
        let least = ShareSettings { fps: 30, quality: Quality::P720 };
        let mut pace = Pace::new(least);
        (0..10).for_each(|_| pace.worked(3.0));
        pace.carry(100_000);
        assert_eq!((pace.settings(), pace.bitrate()), (least, 100_000));
    }
}
