//! Puts the sounds of several programs together. Each arrives by itself, a little earlier or later than the others.

use std::collections::VecDeque;

/// Samples in 10 ms of 48 kHz stereo, which is how much is mixed at once, and how much Windows mostly gives at once.
const STEP: usize = 960;
/// What is kept back of the sound that is furthest ahead, so that the others can catch up (20 ms).
const AHEAD: usize = 2 * STEP;

/// `K` tells the sounds apart.
pub(crate) struct Mixer<K> {
    waiting: Vec<(K, VecDeque<f32>)>,
}

impl<K: PartialEq> Mixer<K> {
    pub fn new() -> Self {
        Self { waiting: Vec::new() }
    }

    /// Only these sounds are left. What is still here of others is dropped.
    pub fn keep(&mut self, sounds: &[K]) {
        self.waiting.retain(|(sound, _)| sounds.contains(sound));
    }

    pub fn push(&mut self, sound: K, samples: &[f32]) {
        let place = self.waiting.iter().position(|(one, _)| *one == sound).unwrap_or_else(|| {
            self.waiting.push((sound, VecDeque::new()));
            self.waiting.len() - 1
        });
        self.waiting[place].1.extend(samples);
    }

    /// The next piece, once enough is here. With `quiet`, nothing more is coming for now, so anything is enough. A single
    /// sound is passed on as it comes.
    pub fn next(&mut self, quiet: bool) -> Option<Vec<f32>> {
        if let [(_, only)] = &mut self.waiting[..] {
            return (!only.is_empty()).then(|| only.drain(..).collect());
        }
        let most = self.waiting.iter().map(|(_, samples)| samples.len()).max()?;
        let enough = if quiet { 1 } else { AHEAD + STEP };
        (most >= enough).then(|| self.mix())
    }

    fn mix(&mut self) -> Vec<f32> {
        let mut mixed = vec![0.0; STEP];
        for (_, samples) in &mut self.waiting {
            let here = samples.len().min(STEP);
            mixed.iter_mut().zip(samples.drain(..here)).for_each(|(sum, sample)| *sum += sample);
        }
        mixed.iter_mut().for_each(|sample| *sample = sample.clamp(-1.0, 1.0));
        mixed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_sound_is_passed_on_at_once() {
        let mut mixer = Mixer::new();
        assert_eq!(mixer.next(false), None);
        mixer.push('a', &[0.1; 100]);
        assert_eq!(mixer.next(false), Some(vec![0.1; 100]));
        assert_eq!(mixer.next(true), None);
    }

    #[test]
    fn sounds_are_added_up_and_none_is_lost() {
        let mut mixer = Mixer::new();
        let (mut a, mut b, mut out) = (0, 0, Vec::new());
        for turn in 0..50 {
            mixer.push('a', &[0.25; STEP]);
            a += STEP;
            // The second one is a step behind, and sometimes comes two at a time.
            if turn % 3 != 0 {
                let samples = if turn % 3 == 1 { STEP } else { 2 * STEP };
                mixer.push('b', &vec![0.5; samples]);
                b += samples;
            }
            while turn > 0
                && let Some(mixed) = mixer.next(false)
            {
                out.extend(mixed);
            }
        }
        while let Some(mixed) = mixer.next(true) {
            out.extend(mixed);
        }
        let sum: f32 = out.iter().sum();
        assert_eq!(sum, a as f32 * 0.25 + b as f32 * 0.5);
        let both = out.iter().filter(|sample| **sample == 0.75).count();
        assert!(both > out.len() * 9 / 10, "together only {both} of {}", out.len());
    }

    #[test]
    fn one_that_stops_does_not_hold_up_the_other() {
        let mut mixer = Mixer::new();
        mixer.push('a', &[0.1; STEP]);
        mixer.push('b', &[0.1; STEP]);
        let mut out = 0;
        for _ in 0..20 {
            mixer.push('a', &[0.1; STEP]);
            while let Some(mixed) = mixer.next(false) {
                out += mixed.len();
            }
        }
        assert!(out >= 18 * STEP, "{out}");
        mixer.keep(&['a']);
        assert_eq!(mixer.next(false).map(|rest| rest.len()), Some(21 * STEP - out));
    }

    #[test]
    fn loud_sounds_together_stay_in_bounds() {
        let mut mixer = Mixer::new();
        mixer.push('a', &[0.9; STEP * 3]);
        mixer.push('b', &[0.9; STEP * 3]);
        assert_eq!(mixer.next(false), Some(vec![1.0; STEP]));
    }
}
