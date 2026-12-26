//! Short sounds that say what happened in a voice channel. They are worked out here rather than recorded, so there is
//! nothing to load and nobody else's work in them.

use std::f32::consts::TAU;
use std::time::Duration;

use crate::SAMPLE_RATE;
use crate::devices::Playback;

/// How loud the loudest moment of a sound is at full volume. That is a lot on paper, but the ear hears notes this low
/// as much quieter than a voice of the same strength.
const PEAK: f32 = 0.42;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chime {
    /// Someone came into the channel: two notes up.
    Join,
    /// Someone left it: the same notes down.
    Leave,
    /// Someone started showing their screen: a run of notes up, landing on a deep chord.
    Live,
    /// We muted or deafened ourselves with a key while another program was in front: a short step down.
    Off,
    /// And undid that: a short step up.
    On,
}

struct Note {
    /// Seconds from the start of the sound.
    at: f32,
    pitch: f32,
    loudness: f32,
    /// Seconds until it has faded to about a third.
    ring: f32,
    /// From -1, left, to 1, right.
    side: f32,
}

const fn note(at: f32, pitch: f32, loudness: f32, ring: f32, side: f32) -> Note {
    Note { at, pitch, loudness, ring, side }
}

// Notes of one key, G major, so sounds that overlap still agree. They are bass notes, which stay pleasant however often
// they are heard.
const G2: f32 = 98.0;
const D3: f32 = 146.83;
const G3: f32 = 196.0;
const B3: f32 = 246.94;
const D4: f32 = 293.66;

const JOIN: &[Note] = &[note(0.0, G2, 0.9, 0.17, 0.0), note(0.13, D3, 1.0, 0.27, 0.0)];
const LEAVE: &[Note] = &[note(0.0, D3, 0.75, 0.16, 0.0), note(0.14, G2, 1.0, 0.28, 0.0)];
const LIVE: &[Note] = &[
    note(0.0, G2, 0.8, 0.18, 0.0),
    note(0.11, D3, 0.75, 0.18, -0.15),
    note(0.22, G3, 0.7, 0.18, 0.15),
    // The chord is spread wide: close together, notes this low turn to mud.
    note(0.34, G2, 1.0, 0.30, 0.0),
    note(0.34, B3, 0.5, 0.28, -0.2),
    note(0.34, D4, 0.4, 0.28, 0.2),
];

const OFF: &[Note] = &[note(0.0, D4, 0.8, 0.06, 0.0), note(0.08, G3, 1.0, 0.10, 0.0)];
const ON: &[Note] = &[note(0.0, G3, 0.8, 0.06, 0.0), note(0.08, D4, 1.0, 0.10, 0.0)];

impl Chime {
    /// Those a sound pack can have its own for.
    pub const ALL: [Self; 3] = [Self::Join, Self::Leave, Self::Live];

    /// The notes, and how loud the sound is beside the loudest of them.
    fn score(self) -> (&'static [Note], f32) {
        match self {
            Self::Join => (JOIN, 0.8),
            Self::Leave => (LEAVE, 0.8),
            Self::Live => (LIVE, 1.0),
            Self::Off => (OFF, 0.55),
            Self::On => (ON, 0.55),
        }
    }

    /// The sound as 48 kHz stereo, left and right in turn. `volume` is from 0 to 1.
    pub fn samples(self, volume: f32) -> Vec<f32> {
        let rate = SAMPLE_RATE as f32;
        let (notes, strength) = self.score();
        // Seven times its ring, a note is a thousandth of what it was.
        let length = notes.iter().map(|note| note.at + note.ring * 7.0).fold(0.0, f32::max);
        let mut out = vec![0.0f32; (length * rate) as usize * 2];
        for note in notes {
            let start = (note.at * rate) as usize;
            // Equal power, so a note is as loud at the side as in the middle.
            let angle = (note.side + 1.0) * TAU / 8.0;
            let (left, right) = (angle.cos(), angle.sin());
            for (n, pair) in out.as_chunks_mut::<2>().0.iter_mut().skip(start).enumerate() {
                let sample = tone(note, n as f32 / rate);
                pair[0] += sample * left;
                pair[1] += sample * right;
            }
        }
        let loudest = out.iter().fold(0.0f32, |most, sample| most.max(sample.abs()));
        let scale = PEAK * strength * volume.clamp(0.0, 1.0) / loudest;
        // The last hundredth of a second runs down to exactly nothing.
        let end = out.len();
        for (n, sample) in out.iter_mut().enumerate() {
            *sample *= scale * ((end - 1 - n) as f32 / (rate / 50.0)).min(1.0);
        }
        out
    }
}

/// Plays a sound (48 kHz stereo) outside a call, through these speakers or the system's default, and returns at once.
pub fn play_alone(samples: Vec<f32>, output: Option<String>) {
    // Without speakers, or a thread, it is simply not heard.
    let _ = std::thread::Builder::new().name("earlybird-sound".into()).spawn(move || {
        let Ok(playback) = Playback::open(output.as_deref()) else { return };
        let length = Duration::from_secs_f32(samples.len() as f32 / 2.0 / SAMPLE_RATE as f32);
        playback.write(&samples);
        // And a little more, for what the speakers still hold when they have taken the last of it.
        std::thread::sleep(length + Duration::from_millis(200));
    });
}

/// A deep, round sound, like a bass string struck with a padded mallet, `t` seconds after it was struck.
fn tone(note: &Note, t: f32) -> f32 {
    // It swells over 25 ms rather than striking at once, which is most of what makes it smooth.
    let attack = (t / 0.025).min(1.0);
    let attack = attack * attack * (3.0 - 2.0 * attack);
    let partial = |times: f32, loudness: f32, ring: f32, turn: f32| {
        loudness * (-t / (note.ring * ring)).exp() * (TAU * (note.pitch * times * t + turn)).sin()
    };
    // Small speakers cannot play notes this low: what is heard there is the higher parts alone, so those are strong.
    // They fade first, as in anything struck. The even ones start a quarter turn on: that way the parts do not all
    // peak at once, which makes room for a fuller sound.
    let parts = partial(1.0, 1.0, 1.0, 0.0)
        + partial(2.0, 0.7, 0.8, 0.25)
        + partial(3.0, 0.35, 0.6, 0.0)
        + partial(4.0, 0.12, 0.45, 0.25);
    note.loudness * attack * parts
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::synth::voice;
    use crate::{Engine, Noise};

    const ALL: [Chime; 3] = [Chime::Join, Chime::Leave, Chime::Live];

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |most, sample| most.max(sample.abs()))
    }

    /// How much of `pitch` there is in one channel between two moments.
    fn strength_of(pitch: f32, samples: &[f32], from: f32, to: f32) -> f32 {
        let rate = SAMPLE_RATE as f32;
        let part = &samples.as_chunks::<2>().0[(from * rate) as usize..(to * rate) as usize];
        let (mut along, mut across) = (0.0, 0.0);
        for (n, [left, right]) in part.iter().enumerate() {
            let turn = TAU * pitch * n as f32 / rate;
            along += (left + right) * turn.cos();
            across += (left + right) * turn.sin();
        }
        along.hypot(across) / part.len() as f32
    }

    #[test]
    fn they_are_short_gentle_and_start_and_end_in_silence() {
        for chime in ALL {
            let samples = chime.samples(1.0);
            let seconds = samples.len() as f32 / 2.0 / SAMPLE_RATE as f32;
            assert!((0.5..2.5).contains(&seconds), "{chime:?} lasts {seconds} s");
            assert!((0.1..=PEAK + 0.001).contains(&peak(&samples)), "{chime:?} peaks at {}", peak(&samples));
            assert!(peak(&samples[..8]) < 0.001 && peak(&samples[samples.len() - 8..]) < 0.0001, "{chime:?} clicks");
            // The biggest step from one moment to the next stays that of a smooth tone: no clicks inside either.
            let step = samples.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max);
            assert!(step < 0.09, "{chime:?} jumps by {step}");
        }
    }

    /// What someone in a call hears for `seconds`, as they hear it.
    fn hear(engine: &mut Engine, seconds: f32) -> Vec<f32> {
        let mut out = vec![0.0; (seconds * SAMPLE_RATE as f32) as usize * 2];
        engine.render(&mut out).unwrap();
        out
    }

    #[test]
    fn a_call_plays_them_unless_deafened() {
        let mut engine = Engine::new(SAMPLE_RATE).unwrap();
        assert_eq!(peak(&hear(&mut engine, 0.1)), 0.0);
        let chime = Chime::Live.samples(1.0);
        engine.play(&chime);
        let heard = hear(&mut engine, 2.5);
        assert_eq!(heard[..chime.len()], chime[..], "it should be heard exactly as it was made");
        assert_eq!(peak(&heard[chime.len()..]), 0.0);

        engine.set_deafened(true);
        engine.play(&chime);
        assert_eq!(peak(&hear(&mut engine, 1.0)), 0.0);
        // Nor does what was missed come out later.
        hear(&mut engine, 1.5);
        engine.set_deafened(false);
        assert_eq!(peak(&hear(&mut engine, 1.0)), 0.0);
    }

    #[test]
    fn overlapping_ones_mix_and_never_blast() {
        let mut engine = Engine::new(SAMPLE_RATE).unwrap();
        for chime in ALL {
            engine.play(&chime.samples(1.0));
        }
        let heard = peak(&hear(&mut engine, 2.5));
        assert!((0.3..0.75).contains(&heard), "all three at once peak at {heard}");
    }

    /// The numbers of the packets sent in an 8 s call where `chime` plays every 2 s. `echo` is how much of the speakers
    /// the microphone hears, 40 ms later, and `loudness` how loud we talk, or 0.
    fn sent(noise: Noise, chime: Option<Chime>, echo: f32, friend_talks: bool, loudness: f32) -> Vec<u32> {
        /// 10 ms of stereo.
        const STEP: usize = 960;
        let mut friend = Engine::new(SAMPLE_RATE).unwrap();
        let mut engine = Engine::new(SAMPLE_RATE).unwrap();
        engine.set_noise(noise).unwrap();
        let chime = chime.map(|chime| chime.samples(1.0));
        let (mut said, mut packets): (Vec<crate::Spoken>, Vec<crate::Spoken>) = (Vec::new(), Vec::new());
        let mut air = VecDeque::from(vec![0.0f32; STEP * 4]);
        for step in 0..800 {
            let talk: Vec<f32> = (step * 480..(step + 1) * 480).map(|n| voice(n, SAMPLE_RATE)).collect();
            if friend_talks {
                friend.capture(&talk, &mut said).unwrap();
            }
            said.drain(..).for_each(|spoken| engine.receive([1; 32], spoken.number, spoken.packet));
            if let Some(chime) = &chime
                && step % 200 == 100
            {
                engine.play(chime);
            }
            let mut out = [0.0; STEP];
            engine.render(&mut out).unwrap();
            air.extend(out);
            let arriving: Vec<f32> = air.drain(..STEP).collect();
            let heard = arriving.as_chunks::<2>().0.iter().map(|[left, right]| (left + right) / 2.0 * echo);
            let microphone: Vec<f32> = heard.zip(&talk).map(|(heard, own)| heard + own * loudness).collect();
            engine.capture(&microphone, &mut packets).unwrap();
        }
        packets.into_iter().map(|spoken| spoken.number).collect()
    }

    /// On speakers, the microphone hears the chime too. That is not someone talking. While a friend talks, a moment of
    /// their echo can get through, as it can without any chime (17 packets here).
    /// Known gap: with strong noise cancelling, at full volume and with the microphone nearly against the speakers (0.8),
    /// the first one in a call can still open it for a moment (18 packets).
    #[test]
    fn the_others_do_not_hear_them_through_our_speakers() {
        for (noise, chime) in [Noise::Standard, Noise::Strong].iter().flat_map(|noise| ALL.map(|chime| (*noise, chime)))
        {
            for echo in [0.1, 0.3, 0.8] {
                for friend_talks in [false, true] {
                    let packets = sent(noise, Some(chime), echo, friend_talks, 0.0).len();
                    let most = match friend_talks {
                        true => 25,
                        false if noise == Noise::Strong && echo > 0.5 => 25,
                        false => 0,
                    };
                    println!("{noise:?}, {chime:?} at {echo}, friend talking: {friend_talks}: {packets}");
                    assert!(
                        packets <= most,
                        "{noise:?}, {chime:?} at {echo}, friend talking {friend_talks}: {packets}"
                    );
                }
            }
        }
    }

    /// Nor may keeping them out cost what we say meanwhile, on headphones or speakers.
    #[test]
    fn what_we_say_during_one_is_sent() {
        for noise in [Noise::Standard, Noise::Strong] {
            for echo in [0.0, 0.3] {
                let without = sent(noise, None, echo, false, 1.0);
                for chime in ALL {
                    let with = sent(noise, Some(chime), echo, false, 1.0);
                    let missing = without.iter().filter(|number| !with.contains(number)).count();
                    println!("{noise:?}, {chime:?} at {echo}: {missing} of {} packets missing", without.len());
                    assert!(without.len() > 350 && missing * 50 < without.len(), "{chime:?} at {echo}: {missing}");
                }
            }
        }
    }

    /// The first words after one are heard like any others, however dull the microphone makes them.
    #[test]
    fn one_that_is_over_changes_nothing() {
        let mut engine = Engine::new(SAMPLE_RATE).unwrap();
        engine.set_noise(Noise::Off).unwrap();
        engine.play(&Chime::Live.samples(1.0));
        let mut packets = Vec::new();
        for _ in 0..400 {
            hear(&mut engine, 0.01);
            engine.capture(&[0.0; 480], &mut packets).unwrap();
        }
        assert!(packets.is_empty());
        // Nothing but bass, which could be the echo of a chime.
        let word: Vec<f32> = (0..4800).map(|n| (TAU * 150.0 * n as f32 / SAMPLE_RATE as f32).sin() * 0.2).collect();
        engine.capture(&word, &mut packets).unwrap();
        assert!(!packets.is_empty());
    }

    #[test]
    fn volume_turns_them_down_to_nothing() {
        for chime in ALL {
            let (full, half) = (peak(&chime.samples(1.0)), peak(&chime.samples(0.5)));
            assert!((half / full - 0.5).abs() < 0.001);
            assert_eq!(peak(&chime.samples(0.0)), 0.0);
        }
    }

    #[test]
    fn joining_goes_up_and_leaving_goes_down() {
        let (join, leave) = (Chime::Join.samples(1.0), Chime::Leave.samples(1.0));
        for (samples, first, second) in [(&join, G2, D3), (&leave, D3, G2)] {
            assert!(strength_of(first, samples, 0.0, 0.08) > 3.0 * strength_of(second, samples, 0.0, 0.08));
            assert!(strength_of(second, samples, 0.3, 0.5) > 3.0 * strength_of(first, samples, 0.3, 0.5));
        }
    }
}
