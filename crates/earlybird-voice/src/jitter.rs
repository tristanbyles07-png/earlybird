//! Puts one person's packets back in order and picks what to play each 20 ms.

use std::collections::BTreeMap;

/// Packets to collect before playing, to ride out uneven arrival.
const MIN_TARGET: usize = 3;
const MAX_TARGET: usize = 8;
/// How far past the target we may fall behind the newest packet.
const MAX_LAG: u32 = 10;
/// Frames filled in before deciding the person stopped talking.
pub(crate) const MAX_CONCEALED: u32 = 3;
/// Frames played on time before daring to shorten the wait again.
const CALM: u32 = 500;
/// A number this far from the expected one means they started over.
const RESTART: u32 = 100;
/// Most packets held for one person.
const CAPACITY: usize = 50;

/// What to play for one 20 ms frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Slot {
    Packet(Vec<u8>),
    /// This one was lost, but the one after it carries a spare copy.
    Recover(Vec<u8>),
    /// Lost or late: invent something that sounds like what came before.
    Conceal,
    Silence,
}

pub struct Jitter {
    packets: BTreeMap<u32, Vec<u8>>,
    /// The number to play next; `None` while waiting for enough to start.
    next: Option<u32>,
    target: usize,
    waited: usize,
    concealed: u32,
    calm: u32,
}

impl Default for Jitter {
    fn default() -> Self {
        Self { packets: BTreeMap::new(), next: None, target: MIN_TARGET, waited: 0, concealed: 0, calm: 0 }
    }
}

impl Jitter {
    pub fn push(&mut self, number: u32, packet: Vec<u8>) {
        if let Some(next) = self.next {
            if number.abs_diff(next) > RESTART {
                self.packets.clear();
                self.next = None;
            } else if number < next {
                // Too late to play: wait a little longer from now on.
                self.target = (self.target + 1).min(MAX_TARGET);
                self.calm = 0;
                return;
            }
        }
        self.packets.insert(number, packet);
        while self.packets.len() > CAPACITY {
            self.packets.pop_first();
        }
    }

    pub fn pop(&mut self) -> Slot {
        let mut next = match self.next {
            Some(next) => next,
            None => {
                let Some(&first) = self.packets.keys().next() else {
                    self.waited = 0;
                    return Slot::Silence;
                };
                // Do not wait for ever: a very short sound may never reach the target.
                self.waited += 1;
                if self.packets.len() < self.target && self.waited < self.target {
                    return Slot::Silence;
                }
                self.waited = 0;
                first
            }
        };
        // Fallen far behind (a stall, or their clock runs fast): skip ahead.
        if let Some(&newest) = self.packets.keys().next_back()
            && newest.saturating_sub(next) > self.target as u32 + MAX_LAG
        {
            next = newest - self.target as u32 + 1;
            self.packets = self.packets.split_off(&next);
        }
        self.next = Some(next.wrapping_add(1));
        if let Some(packet) = self.packets.remove(&next) {
            self.concealed = 0;
            self.calm += 1;
            if self.calm >= CALM {
                self.calm = 0;
                self.target = (self.target - 1).max(MIN_TARGET);
            }
            return Slot::Packet(packet);
        }
        if let Some(following) = self.packets.get(&next.wrapping_add(1)) {
            self.concealed = 0;
            return Slot::Recover(following.clone());
        }
        if !self.packets.is_empty() {
            // Later ones are here, so this one is gone.
            return Slot::Conceal;
        }
        // Nothing at all. Hold our place, in case it is only late.
        self.next = Some(next);
        self.concealed += 1;
        if self.concealed > MAX_CONCEALED {
            self.concealed = 0;
            self.next = None;
            return Slot::Silence;
        }
        Slot::Conceal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(numbers: &[u32]) -> Jitter {
        let mut jitter = Jitter::default();
        numbers.iter().for_each(|n| jitter.push(*n, vec![*n as u8]));
        jitter
    }

    fn play(jitter: &mut Jitter, frames: usize) -> Vec<String> {
        (0..frames)
            .map(|_| match jitter.pop() {
                Slot::Packet(p) => format!("{}", p[0]),
                Slot::Recover(p) => format!("fec{}", p[0]),
                Slot::Conceal => "plc".into(),
                Slot::Silence => "-".into(),
            })
            .collect()
    }

    #[test]
    fn packets_play_in_order_whatever_order_they_arrive() {
        assert_eq!(play(&mut with(&[2, 0, 1]), 3), ["0", "1", "2"]);
    }

    #[test]
    fn playing_waits_for_a_few_packets_but_not_for_ever() {
        let mut jitter = with(&[0]);
        assert_eq!(play(&mut jitter, 3), ["-", "-", "0"]);
    }

    #[test]
    fn a_lost_packet_is_rebuilt_from_the_next_and_two_are_faked_then_rebuilt() {
        assert_eq!(play(&mut with(&[0, 2, 3]), 4), ["0", "fec2", "2", "3"]);
        assert_eq!(play(&mut with(&[0, 3, 4]), 5), ["0", "plc", "fec3", "3", "4"]);
    }

    #[test]
    fn silence_after_someone_stops_and_a_fresh_start_when_they_speak_again() {
        let mut jitter = with(&[0, 1, 2]);
        assert_eq!(play(&mut jitter, 7), ["0", "1", "2", "plc", "plc", "plc", "-"]);
        [60, 61, 62].iter().for_each(|n| jitter.push(*n, vec![*n as u8]));
        assert_eq!(play(&mut jitter, 3), ["60", "61", "62"]);
    }

    #[test]
    fn a_packet_that_is_only_late_still_plays() {
        let mut jitter = with(&[0, 1, 2]);
        assert_eq!(play(&mut jitter, 4), ["0", "1", "2", "plc"]);
        jitter.push(3, vec![3]);
        assert_eq!(play(&mut jitter, 1), ["3"]);
    }

    #[test]
    fn packets_too_late_to_play_make_it_wait_longer() {
        let mut jitter = with(&[0, 2, 3]);
        play(&mut jitter, 2);
        jitter.push(1, vec![1]);
        assert_eq!(jitter.target, MIN_TARGET + 1);
    }

    #[test]
    fn falling_far_behind_skips_ahead() {
        let mut jitter = with(&[0, 1, 2]);
        play(&mut jitter, 1);
        (3..40).for_each(|n| jitter.push(n, vec![n as u8]));
        assert_eq!(play(&mut jitter, 3), ["37", "38", "39"]);
    }

    #[test]
    fn numbers_starting_over_are_followed() {
        let mut jitter = with(&[500, 501, 502]);
        play(&mut jitter, 2);
        [0, 1, 2].iter().for_each(|n| jitter.push(*n, vec![*n as u8]));
        assert_eq!(play(&mut jitter, 3), ["0", "1", "2"]);
    }
}
