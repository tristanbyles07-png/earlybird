//! How much each person's connection carries, judged once a second, so that they get as much as it takes and no more.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// What may wait to be sent as datagrams. When a connection cannot keep up, the oldest goes: sound that is late is no use.
pub(crate) const DATAGRAMS_WAITING: usize = 16 * 1024;

/// Decides when to try giving more again after trouble: after some quiet seconds, and longer each time that brings the
/// trouble back.
struct Patience {
    quiet: u32,
    needed: u32,
    least: u32,
    /// Seconds since we last gave more.
    tried: u32,
}

impl Patience {
    const MOST: u32 = 120;

    fn new(least: u32) -> Self {
        Self { quiet: 0, needed: least, least, tried: u32::MAX }
    }

    fn trouble(&mut self) {
        self.needed = if self.tried < self.needed { (self.needed * 2).min(Self::MOST) } else { self.least };
        (self.quiet, self.tried) = (0, u32::MAX);
    }

    /// Another quiet second. True if it is time to give more.
    fn quiet(&mut self) -> bool {
        self.quiet += 1;
        self.tried = self.tried.saturating_add(1);
        let enough = self.quiet >= self.needed;
        if enough {
            (self.quiet, self.tried) = (0, 0);
        }
        enough
    }
}

/// How well our voice gets to one person.
pub(crate) struct Line {
    /// Packets sent to them and lost, when last counted.
    packets: Option<(u64, u64)>,
    /// They get the light version of our voice.
    pub weak: bool,
    patience: Patience,
}

impl Default for Line {
    fn default() -> Self {
        Self { packets: None, weak: false, patience: Patience::new(10) }
    }
}

impl Line {
    /// The part of the packets lost in a second that makes a line weak, and the part that is nothing to speak of.
    const LOSSY: f32 = 0.05;
    const CLEAR: f32 = 0.01;
    /// Fewer packets than this say nothing.
    const ENOUGH: u64 = 20;

    /// `packets` are those sent and lost since they connected, and `waiting` the bytes still to go out.
    pub fn judge(&mut self, packets: (u64, u64), waiting: usize) {
        let before = self.packets.replace(packets).unwrap_or(packets);
        let (sent, lost) = (packets.0.saturating_sub(before.0), packets.1.saturating_sub(before.1));
        let loss = if sent < Self::ENOUGH { 0.0 } else { lost as f32 / sent as f32 };
        if loss >= Self::LOSSY || waiting > DATAGRAMS_WAITING / 2 {
            if !self.weak {
                self.patience.trouble();
            }
            (self.weak, self.patience.quiet) = (true, 0);
        } else if self.weak && loss > Self::CLEAR {
            self.patience.quiet = 0;
        } else if self.weak {
            self.weak = !self.patience.quiet();
        } else {
            self.patience.tried = self.patience.tried.saturating_add(1);
        }
    }
}

/// How the pictures of a screen get to one watcher.
#[derive(Default)]
pub(crate) struct Transit {
    /// When each picture that has not arrived was sent, and its size.
    under_way: VecDeque<(Instant, usize)>,
    /// Bytes that arrived since the last judgement.
    arrived: usize,
    /// Pictures had to be skipped since then.
    pub skipped: bool,
}

impl Transit {
    /// How late the oldest picture may be, beyond the time any answer takes.
    const LATE: Duration = Duration::from_millis(300);

    pub fn sent(&mut self, bytes: usize, now: Instant) {
        self.under_way.push_back((now, bytes));
    }

    /// Only this many have not arrived.
    pub fn left(&mut self, count: usize) {
        while self.under_way.len() > count {
            self.arrived += self.under_way.pop_front().map_or(0, |(_, bytes)| bytes);
        }
    }

    pub fn count(&self) -> usize {
        self.under_way.len()
    }

    /// Whether they cannot keep up, and the bits that arrived in the last `second`.
    fn judge(&mut self, round_trip: Duration, second: Duration, now: Instant) -> (bool, f64) {
        let late = self.under_way.front().is_some_and(|(at, _)| now.duration_since(*at) > round_trip + Self::LATE);
        let bits = std::mem::take(&mut self.arrived) as f64 * 8.0 / second.as_secs_f64().max(0.1);
        (std::mem::take(&mut self.skipped) || late, bits)
    }
}

/// The bits a second our screen is sent at: what the slowest watcher keeps up with. Below a quarter of what the quality
/// asks for it goes no further down, and someone slower than that has pictures skipped instead.
pub(crate) struct Flow {
    full: u32,
    now: u32,
    patience: Patience,
    judged: Option<Instant>,
}

impl Flow {
    pub fn new(full: u32) -> Self {
        Self { full, now: full, patience: Patience::new(4), judged: None }
    }

    /// Judges everyone watching, each with the time an answer from them takes. The new rate, if it has changed.
    pub fn judge<'a>(
        &mut self,
        watchers: impl Iterator<Item = (&'a mut Transit, Duration)>,
        now: Instant,
    ) -> Option<u32> {
        let second = now.duration_since(self.judged.replace(now)?);
        let mut carried: Option<f64> = None;
        for (transit, round_trip) in watchers {
            let (strained, bits) = transit.judge(round_trip, second, now);
            if strained {
                carried = Some(carried.map_or(bits, |least| least.min(bits)));
            }
        }
        let before = self.now;
        let now = f64::from(self.now);
        let next = match carried {
            Some(bits) => {
                self.patience.trouble();
                // A little under what gets there, so that what has piled up gets there too.
                (bits * 0.8).clamp(now * 0.5, now * 0.85)
            }
            None if self.now < self.full && self.patience.quiet() => now * 1.2,
            None => now,
        };
        self.now = (next as u32).clamp(self.full / 4, self.full);
        (self.now != before).then_some(self.now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lossy_line_gets_the_light_voice_until_it_has_been_clear_for_a_while() {
        let mut line = Line::default();
        let (mut sent, mut lost) = (0, 0);
        let mut second = |line: &mut Line, percent: u64, waiting: usize| {
            (sent, lost) = (sent + 100, lost + percent);
            line.judge((sent, lost), waiting);
            line.weak
        };
        assert!((0..30).all(|_| !second(&mut line, 2, 0)), "losing little is no reason");
        assert!(second(&mut line, 8, 0));
        assert_eq!((0..100).take_while(|_| second(&mut line, 0, 0)).count(), 9);
        // It comes back at once: so the next try takes twice as long.
        assert!(second(&mut line, 8, 0));
        assert_eq!((0..100).take_while(|_| second(&mut line, 0, 0)).count(), 19);
        // After a long time without trouble, that is forgotten.
        (0..200).for_each(|_| assert!(!second(&mut line, 0, 0)));
        assert!(second(&mut line, 0, DATAGRAMS_WAITING), "sound piles up");
        assert_eq!((0..100).take_while(|_| second(&mut line, 0, 0)).count(), 9);
    }

    #[test]
    fn a_few_packets_say_nothing() {
        let mut line = Line::default();
        line.judge((1000, 900), 0);
        assert!(!line.weak, "what was before is not ours to judge");
        line.judge((1010, 905), 0);
        assert!(!line.weak);
    }

    /// Sends 60 pictures a second through a line that carries `carries(second)` bits a second and takes 40 ms each way.
    /// The rate at the end of each second, and the longest any picture took in it.
    fn simulate(full: u32, seconds: u32, carries: impl Fn(u32) -> f64) -> Vec<(u32, Duration)> {
        const STEP: Duration = Duration::from_micros(1_000_000 / 60);
        const EACH_WAY: Duration = Duration::from_millis(40);
        let start = Instant::now();
        let (mut flow, mut transit) = (Flow::new(full), Transit::default());
        let (mut rate, mut results) = (full, Vec::new());
        // Where the line is busy until, and when the watcher's word of each picture is back.
        let mut free = start;
        let mut words: VecDeque<Instant> = VecDeque::new();
        for second in 0..seconds {
            let mut longest = Duration::ZERO;
            for frame in 0..60 {
                let now = start + STEP * (second * 60 + frame);
                while words.front().is_some_and(|back| *back <= now) {
                    words.pop_front();
                }
                transit.left(words.len());
                if transit.count() >= 45 {
                    transit.skipped = true;
                    continue;
                }
                let bytes = rate as usize / 8 / 60;
                transit.sent(bytes, now);
                free = free.max(now) + Duration::from_secs_f64(bytes as f64 * 8.0 / carries(second));
                longest = longest.max(free + EACH_WAY - now);
                words.push_back(free + EACH_WAY * 2);
            }
            let now = start + STEP * (second + 1) * 60;
            if let Some(new) = flow.judge([(&mut transit, EACH_WAY * 2)].into_iter(), now) {
                rate = new;
            }
            results.push((rate, longest));
        }
        results
    }

    #[test]
    fn a_stream_slows_down_to_what_the_line_carries_and_comes_back() {
        // Room for all of it, then for less than half, then for all of it again.
        let seconds = simulate(8_000_000, 180, |second| if (20..80).contains(&second) { 3_500_000.0 } else { 20e6 });
        assert!(seconds[..20].iter().all(|(rate, _)| *rate == 8_000_000), "it was lowered for nothing");
        let slow = &seconds[30..80];
        let most = slow.iter().map(|(rate, _)| *rate).max().unwrap();
        let mean = slow.iter().map(|(rate, _)| f64::from(*rate)).sum::<f64>() / slow.len() as f64;
        let late = slow.iter().filter(|(_, longest)| *longest > Duration::from_millis(400)).count();
        println!("on a line of 3.5 Mbit/s: {mean:.0} on average, {most} at most, late in {late} of 50 seconds");
        assert!((2_000_000.0..3_500_000.0).contains(&mean), "{mean}");
        assert!(late <= 10, "late in {late} of 50 seconds");
        assert_eq!(seconds.last().unwrap().0, 8_000_000, "it never came back");
    }

    #[test]
    fn a_stream_is_not_lowered_for_ever_for_one_hopeless_line() {
        let seconds = simulate(8_000_000, 60, |_| 500_000.0);
        assert!(seconds.iter().all(|(rate, _)| *rate >= 2_000_000));
        assert_eq!(seconds[30].0, 2_000_000);
    }
}
