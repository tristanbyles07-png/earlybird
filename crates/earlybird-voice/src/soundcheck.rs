//! Hearing ourselves the way the others do. What we say goes the whole way it goes in a call, but for the network, and
//! is played back once we are done.
//!
//! Playing it back at once would do on headphones. Out of speakers it comes back into the microphone and goes round and
//! round, and an echo canceller that knows of it takes out our own voice as well.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::{Audio, Cuts, Noise, PeerId, ScreenLinks, Session};

/// We are done once nothing was sent for this long. The microphone itself stays open for a moment before that...
const PAUSE: Duration = Duration::from_millis(400);
/// ...or, if it never gets quiet, once there is this much to play back.
const LONGEST: Duration = Duration::from_secs(6);
/// For how long after that the microphone is still left out. Wireless speakers are slow.
const AFTER: Duration = Duration::from_millis(400);
/// How much sound there is in a packet.
const PACKET: Duration = Duration::from_millis(20);

/// Who we hear ourselves as.
const PARROT: PeerId = [0; 32];

/// Listens, and then repeats what it heard at the pace it was said.
struct Parrot {
    /// Numbered as they were sent, so a pause between them can be told.
    said: VecDeque<(u32, Vec<u8>)>,
    last_heard: Instant,
    /// Since when it repeats, and the number of the first packet.
    began: Option<(Instant, u32)>,
}

impl Parrot {
    fn new(now: Instant) -> Self {
        Self { said: VecDeque::new(), last_heard: now, began: None }
    }

    fn is_repeating(&self) -> bool {
        self.began.is_some()
    }

    fn hear(&mut self, number: u32, packet: Vec<u8>, now: Instant) {
        if !self.is_repeating() {
            self.said.push_back((number, packet));
            self.last_heard = now;
        }
    }

    /// What is to be played now, if anything.
    fn repeat(&mut self, now: Instant) -> Vec<(u32, Vec<u8>)> {
        let after = |first: u32, number: u32| PACKET * number.wrapping_sub(first);
        let (began, first) = match (self.began, self.said.front(), self.said.back()) {
            (Some(began), ..) => began,
            (None, Some((first, _)), Some((last, _)))
                if now - self.last_heard >= PAUSE || after(*first, *last) >= LONGEST =>
            {
                *self.began.insert((now, *first))
            }
            _ => return Vec::new(),
        };
        let mut due = Vec::new();
        while let Some((number, packet)) = self.said.pop_front_if(|(number, _)| now >= began + after(first, *number)) {
            due.push((number, packet));
            self.last_heard = now;
        }
        if self.said.is_empty() && now - self.last_heard >= AFTER {
            self.began = None;
        }
        due
    }
}

struct Shared {
    session: Session,
    repeating: AtomicBool,
    stop: AtomicBool,
}

/// It lasts until this is dropped.
pub struct SoundCheck {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl SoundCheck {
    pub fn start(audio: Audio, noise: Noise, cuts: Cuts) -> Result<Self> {
        let (outgoing, said) = async_channel::unbounded();
        let (back, incoming) = async_channel::unbounded();
        let screen = ScreenLinks { heard: async_channel::unbounded().1, said: async_channel::unbounded().0 };
        let session = Session::start(audio, false, false, noise, incoming, outgoing, screen)?;
        session.set_cuts(cuts);
        let shared = Arc::new(Shared { session, repeating: AtomicBool::default(), stop: AtomicBool::default() });
        let thread = std::thread::Builder::new().name("earlybird-soundcheck".into()).spawn({
            let shared = shared.clone();
            move || {
                let mut parrot = Parrot::new(Instant::now());
                while !shared.stop.load(Ordering::Relaxed) {
                    let now = Instant::now();
                    while let Ok((number, packet, _)) = said.try_recv() {
                        parrot.hear(number, packet, now);
                    }
                    let due = parrot.repeat(now);
                    shared.repeating.store(parrot.is_repeating(), Ordering::Relaxed);
                    shared.session.set_muted(parrot.is_repeating());
                    for (number, packet) in due {
                        let _ = back.try_send((PARROT, number, packet));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        })?;
        Ok(Self { shared, thread: Some(thread) })
    }

    /// The sound itself, for all that can be changed about it meanwhile.
    pub fn session(&self) -> &Session {
        &self.shared.session
    }

    /// Whether we get to hear ourselves now. The microphone is left out meanwhile.
    pub fn is_repeating(&self) -> bool {
        self.shared.repeating.load(Ordering::Relaxed)
    }
}

impl Drop for SoundCheck {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::level;
    use crate::synth::voice;
    use crate::{BLOCK, Engine, SAMPLE_RATE, Spoken};

    fn at(start: Instant, milliseconds: u64) -> Instant {
        start + Duration::from_millis(milliseconds)
    }

    #[test]
    fn it_repeats_what_was_said_once_it_is_quiet() {
        let start = Instant::now();
        let mut parrot = Parrot::new(start);
        let mut heard = Vec::new();
        for now in (0..3000).step_by(5) {
            // Two words, with a pause between them in which nothing is sent.
            if now % 20 == 0 && (now < 200 || (500..700).contains(&now)) {
                parrot.hear(7 + now as u32 / 20, vec![(now / 20) as u8], at(start, now));
            }
            let due = parrot.repeat(at(start, now));
            assert_eq!(parrot.is_repeating(), (1080..2160).contains(&now), "after {now} ms");
            heard.extend(due.into_iter().map(|(number, packet)| (now, number, packet[0])));
        }
        // All of it, in the same rhythm, 1080 ms after it was said.
        let said = (0..10).chain(25..35).map(|n| (1080 + n * 20, 7 + n as u32, n as u8));
        assert_eq!(heard, said.collect::<Vec<_>>());
    }

    #[test]
    fn it_does_not_wait_for_ever() {
        let start = Instant::now();
        let mut parrot = Parrot::new(start);
        let mut began = None;
        for now in (0..8000).step_by(5) {
            if now % 20 == 0 {
                parrot.hear(now as u32 / 20, vec![0], at(start, now));
            }
            parrot.repeat(at(start, now));
            began = began.or(parrot.is_repeating().then_some(now));
        }
        assert_eq!(began, Some(LONGEST.as_millis() as u64));
        assert!(parrot.said.len() < 300, "what is said meanwhile is left out");
    }

    /// Out of speakers, what is played back is in the microphone again. It must not be taken for something new.
    #[test]
    fn it_does_not_repeat_itself_through_speakers() {
        // How much of what is played comes back, and how many steps of 10 ms later.
        for (share, late) in [(0.0, 6), (0.3, 6), (0.3, 30), (1.0, 6), (1.0, 30)] {
            let start = Instant::now();
            let (mut engine, mut parrot) = (Engine::new(SAMPLE_RATE).unwrap(), Parrot::new(start));
            let mut room = VecDeque::from(vec![[0.0; BLOCK]; late]);
            let (mut heard, mut times, mut before) = (Vec::new(), 0, false);
            for step in 0..1500 {
                let now = at(start, step as u64 * 10);
                // Two seconds of talking, and then nothing.
                let echo = room.pop_front().unwrap();
                let said = |n: usize| if step < 200 { voice(step * BLOCK + n, SAMPLE_RATE) } else { 0.0 };
                let sound: Vec<f32> = echo.iter().enumerate().map(|(n, echo)| said(n) + echo * share).collect();
                let mut spoken = Vec::new();
                engine.capture(&sound, &mut spoken).unwrap();
                for Spoken { number, packet, .. } in spoken {
                    parrot.hear(number, packet, now);
                }
                for (number, packet) in parrot.repeat(now) {
                    engine.receive(PARROT, number, packet);
                }
                engine.set_muted(parrot.is_repeating());
                times += usize::from(parrot.is_repeating() && !before);
                before = parrot.is_repeating();
                let mut out = [0.0; BLOCK * 2];
                engine.render(&mut out).unwrap();
                let played: [f32; BLOCK] = std::array::from_fn(|n| (out[n * 2] + out[n * 2 + 1]) / 2.0);
                heard.extend(played);
                room.push_back(played);
            }
            let at = |second: usize| second * SAMPLE_RATE as usize;
            assert!(level(&heard[..at(2)]) < 0.001, "it interrupts");
            assert!(level(&heard[at(3)..at(4)]) > 0.05, "nothing was heard");
            assert!(times == 1 && level(&heard[at(6)..]) < 0.001, "{share} of it back after {late}0 ms: {times} times");
        }
    }

    #[test]
    fn we_hear_ourselves_and_the_microphone_is_left_out_meanwhile() {
        let check = SoundCheck::start(Audio::Test { input: "headset".into() }, Noise::Standard, Cuts::new()).unwrap();
        let until = |what: &str, happened: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !happened() {
                assert!(Instant::now() < deadline, "{what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        until("the microphone is heard", &|| check.session().status().talking);
        assert!(!check.is_repeating() && check.session().status().speakers.is_empty());
        std::thread::sleep(Duration::from_millis(500));
        // The made-up voice never pauses, so it is cut off.
        check.session().set_cuts([("headset".into(), -1.0)].into());
        until("it is played back", &|| check.session().status().speakers.contains(&PARROT));
        assert!(check.is_repeating() && !check.session().status().talking);
        until("that ends", &|| !check.is_repeating());
        check.session().set_cuts(Cuts::new());
        until("the microphone is heard again", &|| check.session().status().talking);
    }
}
