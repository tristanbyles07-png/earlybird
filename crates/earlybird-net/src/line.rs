//! How much each person's connection carries, judged all the time, so that they get as much as it takes and no more.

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
    /// When we heard of those that arrived lately, and their size.
    arrived: VecDeque<(Instant, usize)>,
    /// Pictures had to be skipped since the last judgement.
    pub skipped: bool,
    /// How old the oldest under way was when they were last behind, and when to look again.
    behind: Option<(Duration, Instant)>,
}

/// How someone gets on with the pictures they are sent.
enum Keeping {
    Up,
    /// They are behind, but catching up.
    On,
    /// They cannot keep up with more than this many bits a second.
    To(f64),
}

impl Transit {
    /// How late the oldest picture may be, beyond the time any answer takes.
    const LATE: Duration = Duration::from_millis(150);
    /// The time over which arrivals are counted, and in which catching up shows.
    const WHILE: Duration = Duration::from_millis(300);

    pub fn sent(&mut self, bytes: usize, now: Instant) {
        self.under_way.push_back((now, bytes));
    }

    /// Only this many have not arrived.
    pub fn left(&mut self, count: usize, now: Instant) {
        while self.under_way.len() > count {
            self.arrived.extend(self.under_way.pop_front().map(|(_, bytes)| (now, bytes)));
        }
        while self.arrived.front().is_some_and(|(at, _)| now.duration_since(*at) > Self::WHILE) {
            self.arrived.pop_front();
        }
    }

    pub fn count(&self) -> usize {
        self.under_way.len()
    }

    /// How long the oldest picture that has not arrived has been under way.
    pub fn age(&self, now: Instant) -> Duration {
        self.under_way.front().map_or(Duration::ZERO, |(at, _)| now.duration_since(*at))
    }

    fn judge(&mut self, round_trip: Duration, now: Instant) -> Keeping {
        let age = self.age(now);
        if !std::mem::take(&mut self.skipped) {
            if age <= round_trip + Self::LATE {
                self.behind = None;
                return Keeping::Up;
            }
            match self.behind {
                Some((_, again)) if now < again => return Keeping::On,
                Some((before, _)) if age + Self::WHILE / 15 < before => {
                    self.behind = Some((age, now + Self::WHILE));
                    return Keeping::On;
                }
                _ => {}
            }
        }
        self.behind = Some((age, now + Self::WHILE));
        let bytes: usize = self.arrived.iter().map(|(_, bytes)| bytes).sum();
        Keeping::To(bytes as f64 * 8.0 / Self::WHILE.as_secs_f64())
    }
}

/// The bits a second our screen is sent at: what the slowest watcher keeps up with. Below a quarter of what the quality
/// asks for it goes no further down, and someone slower than that has pictures skipped instead.
pub(crate) struct Flow {
    full: u32,
    now: u32,
    patience: Patience,
    /// When it was last lowered, and what it was before that trouble.
    lowered: Option<(Instant, u32)>,
    /// When the last quiet second was over.
    quiet: Option<Instant>,
}

impl Flow {
    /// When everyone has caught up this soon after it was lowered, a line had only stopped for a moment.
    const MOMENT: Duration = Duration::from_millis(400);
    const SECOND: Duration = Duration::from_secs(1);

    pub fn new(full: u32) -> Self {
        Self { full, now: full, patience: Patience::new(4), lowered: None, quiet: None }
    }

    /// Judges everyone watching, each with the time an answer from them takes. The new rate, if it has changed.
    pub fn judge<'a>(
        &mut self,
        watchers: impl Iterator<Item = (&'a mut Transit, Duration)>,
        now: Instant,
    ) -> Option<u32> {
        let (mut behind, mut carried) = (false, None::<f64>);
        for (transit, round_trip) in watchers {
            match transit.judge(round_trip, now) {
                Keeping::Up => {}
                Keeping::On => behind = true,
                Keeping::To(bits) => carried = Some(carried.map_or(bits, |least| least.min(bits))),
            }
        }
        let before = self.now;
        let rate = f64::from(self.now);
        let quiet = *self.quiet.get_or_insert(now);
        let recent = self.lowered.filter(|(at, _)| now.duration_since(*at) < Self::MOMENT);
        if let Some(bits) = carried {
            if recent.is_none() {
                self.patience.trouble();
            }
            (self.lowered, self.quiet) = (Some((now, recent.map_or(before, |(_, from)| from))), Some(now));
            // A little under what gets there, so that what has piled up gets there too.
            self.now = (bits * 0.85).clamp(rate * 0.5, rate * 0.85) as u32;
        } else if behind {
            self.quiet = Some(now);
        } else if let Some((_, from)) = recent {
            (self.now, self.lowered) = (from, None);
        } else if now.duration_since(quiet) >= Self::SECOND {
            self.quiet = Some(now);
            if self.now < self.full && self.patience.quiet() {
                self.now = (rate * 1.2) as u32;
            }
        }
        self.now = self.now.clamp(self.full / 4, self.full);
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
    /// The rate at the end of each second, and the longest any picture took in it. Word of what arrived comes 20 times a
    /// second.
    fn simulate(full: u32, seconds: u32, carries: impl Fn(f64) -> f64) -> Vec<(u32, Duration)> {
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
                if frame % 3 == 0 {
                    while words.front().is_some_and(|back| *back <= now) {
                        words.pop_front();
                    }
                    transit.left(words.len(), now);
                    if let Some(new) = flow.judge([(&mut transit, EACH_WAY * 2)].into_iter(), now) {
                        rate = new;
                    }
                }
                if transit.count() >= 45 {
                    transit.skipped = true;
                    continue;
                }
                let bytes = rate as usize / 8 / 60;
                transit.sent(bytes, now);
                free = free.max(now);
                // Bit by bit, as the line may change on the way.
                let mut bits = bytes as f64 * 8.0;
                while bits > 0.0 {
                    let speed = carries((free - start).as_secs_f64());
                    let step = (bits / speed).min(0.001);
                    (free, bits) = (free + Duration::from_secs_f64(step), bits - speed * step - 1e-6);
                }
                longest = longest.max(free + EACH_WAY - now);
                words.push_back(free + EACH_WAY * 2);
            }
            results.push((rate, longest));
        }
        results
    }

    #[test]
    fn a_stream_slows_down_to_what_the_line_carries_and_comes_back() {
        // Room for all of it, then for less than half, then for all of it again.
        let seconds = simulate(8_000_000, 180, |time| if (20.0..80.0).contains(&time) { 3_500_000.0 } else { 20e6 });
        assert!(seconds[..20].iter().all(|(rate, _)| *rate == 8_000_000), "it was lowered for nothing");
        assert!(seconds[21].0 < 3_500_000, "it took too long: {:?}", &seconds[20..24]);
        let slow = &seconds[23..80];
        let mean = slow.iter().map(|(rate, _)| f64::from(*rate)).sum::<f64>() / slow.len() as f64;
        let late = slow.iter().filter(|(_, longest)| *longest > Duration::from_millis(300)).count();
        println!("on a line of 3.5 Mbit/s: {mean:.0} on average, late in {late} of {} seconds", slow.len());
        assert!((2_400_000.0..3_500_000.0).contains(&mean), "{mean}");
        assert!(late <= 6, "late in {late} of {} seconds", slow.len());
        assert_eq!(seconds.last().unwrap().0, 8_000_000, "it never came back");
    }

    #[test]
    fn a_line_that_stops_for_a_moment_does_not_make_the_picture_worse() {
        // Nothing gets through for a quarter of a second, every five seconds.
        let seconds = simulate(8_000_000, 60, |time| if time % 5.0 < 0.25 { 100_000.0 } else { 50e6 });
        let full = seconds.iter().filter(|(rate, _)| *rate == 8_000_000).count();
        assert!(full >= 55, "full sharpness in {full} of 60 seconds");
    }

    #[test]
    fn a_stream_is_not_lowered_for_ever_for_one_hopeless_line() {
        let seconds = simulate(8_000_000, 60, |_| 500_000.0);
        assert!(seconds.iter().all(|(rate, _)| *rate >= 2_000_000));
        assert_eq!(seconds[30].0, 2_000_000);
    }
}
