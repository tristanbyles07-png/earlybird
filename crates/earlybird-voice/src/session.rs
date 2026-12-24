//! Connects a microphone and speakers (or a made-up voice) to an engine, on a
//! thread of its own.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use async_channel::{Receiver, Sender};

use crate::devices::{Capture, Playback};
use crate::screen_sound::ScreenSound;
use crate::synth::voice;
use crate::{BLOCK, Engine, Noise, PeerId, SAMPLE_RATE, Spoken, Volumes, noise, priority};

/// Sound kept ready for the speakers: 40 ms, growing to 120 ms if it runs out.
const MIN_BUFFER: usize = 4 * BLOCK;
const MAX_BUFFER: usize = 12 * BLOCK;
/// Capture and device delays on top of that, for the echo canceller's first guess.
const OTHER_DELAY_MS: usize = 20;
/// A chime that could not be played by now, for want of speakers, is old news.
const CHIME_KEEPS: Duration = Duration::from_secs(1);

/// Where sound comes from and goes to.
pub enum Audio {
    /// `None` means the system's default device.
    Devices { input: Option<String>, output: Option<String> },
    /// A made-up voice for a microphone, and no speakers. For tests.
    Test,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Our voice is being sent.
    pub talking: bool,
    /// Who can be heard.
    pub speakers: BTreeSet<PeerId>,
    /// What is not working, in words.
    pub problem: Option<String>,
}

#[derive(Default)]
struct Control {
    muted: AtomicBool,
    deafened: AtomicBool,
    /// Someone's connection needs less than our full voice.
    light: AtomicBool,
    stop: AtomicBool,
    noise: Mutex<Noise>,
    status: Mutex<Status>,
    /// Volumes the engine has yet to hear of.
    volumes: Mutex<Option<Volumes>>,
    /// The sound of our shared screen (48 kHz stereo, left and right in turn), while we share with sound.
    sharing: Mutex<Option<Receiver<Vec<f32>>>>,
    /// Chimes to play, and when each was asked for.
    chimes: Mutex<Vec<(Instant, Vec<f32>)>>,
    /// The same for soundboard sounds.
    board: Mutex<Vec<(Instant, Vec<f32>)>>,
}

/// Where the sound that goes with screen sharing comes from and goes to.
pub struct ScreenLinks {
    /// (number, packet) from the screen we are watching.
    pub heard: Receiver<(u32, Vec<u8>)>,
    /// Takes (number, packet) of our own shared screen.
    pub said: Sender<(u32, Vec<u8>)>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 20 ms of our voice to send: its number, the packet, and a smaller one for weak connections while anyone has one.
pub type Said = (u32, Vec<u8>, Option<Vec<u8>>);

/// A call's audio. Everything stops when this is dropped.
pub struct Session {
    control: Arc<Control>,
    thread: Option<JoinHandle<()>>,
}

impl Session {
    /// `incoming` carries other people's packets, `outgoing` takes ours.
    pub fn start(
        audio: Audio,
        muted: bool,
        deafened: bool,
        noise: Noise,
        incoming: Receiver<(PeerId, u32, Vec<u8>)>,
        outgoing: Sender<Said>,
        screen: ScreenLinks,
    ) -> Result<Self> {
        let control = Arc::new(Control::default());
        control.muted.store(muted, Ordering::Relaxed);
        control.deafened.store(deafened, Ordering::Relaxed);
        // Packets left over from a call before this one are stale.
        while incoming.try_recv().is_ok() {}
        let (ready, started) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new().name("earlybird-voice".into()).spawn({
            let control = control.clone();
            move || match Engine::new(SAMPLE_RATE) {
                Ok(engine) => {
                    let _ = ready.send(Ok(()));
                    priority::ahead_of_the_rest();
                    run(engine, audio, &control, &incoming, &outgoing, &screen);
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            }
        })?;
        started.recv().context("the audio thread stopped while starting")??;
        let session = Self { control, thread: Some(thread) };
        session.set_noise(noise);
        Ok(session)
    }

    /// What to do about noise around the microphone.
    pub fn set_noise(&self, noise: Noise) {
        *lock(&self.control.noise) = noise;
        if noise == Noise::Strong && !noise::is_ready() {
            // The call goes on meanwhile, with what it has.
            let load = noise::get_ready;
            let _ = std::thread::Builder::new().name("earlybird-noise".into()).spawn(load);
        }
    }

    pub fn set_muted(&self, muted: bool) {
        self.control.muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_deafened(&self, deafened: bool) {
        self.control.deafened.store(deafened, Ordering::Relaxed);
    }

    /// Whether to make a lighter version of our voice too, for those whose connection is weak.
    pub fn set_light(&self, wanted: bool) {
        self.control.light.store(wanted, Ordering::Relaxed);
    }

    /// How loud each person should be here.
    pub fn set_volumes(&self, volumes: Volumes) {
        *lock(&self.control.volumes) = Some(volumes);
    }

    pub fn status(&self) -> Status {
        lock(&self.control.status).clone()
    }

    /// Plays a chime (48 kHz stereo) along with the call, for us alone.
    pub fn chime(&self, sound: Vec<f32>) {
        let mut chimes = lock(&self.control.chimes);
        chimes.retain(|(asked, _)| asked.elapsed() < CHIME_KEEPS);
        chimes.push((Instant::now(), sound));
    }

    /// Plays a soundboard sound (48 kHz stereo) along with the call.
    pub fn play_board(&self, sound: Vec<f32>) {
        let mut board = lock(&self.control.board);
        board.retain(|(asked, _)| asked.elapsed() < CHIME_KEEPS);
        board.push((Instant::now(), sound));
    }

    /// Sends the sound of our shared screen (48 kHz stereo) alongside, until given `None`.
    pub fn share_sound(&self, sound: Option<Receiver<Vec<f32>>>) {
        *lock(&self.control.sharing) = sound;
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

trait Io {
    /// Appends what the microphone heard since last time.
    fn capture(&mut self, engine: &mut Engine, into: &mut Vec<f32>);
    /// How many moments of sound the speakers are ready for.
    fn wanted(&mut self, engine: &mut Engine) -> usize;
    /// Plays stereo: left and right in turn.
    fn play(&mut self, samples: &[f32]);
    fn problem(&self) -> Option<String>;
}

fn run(
    mut engine: Engine,
    audio: Audio,
    control: &Control,
    incoming: &Receiver<(PeerId, u32, Vec<u8>)>,
    outgoing: &Sender<Said>,
    screen: &ScreenLinks,
) {
    let mut io: Box<dyn Io> = match audio {
        Audio::Devices { input, output } => Box::new(Devices::new(input, output)),
        Audio::Test => Box::new(Test { started: Instant::now(), captured: 0, played: 0 }),
    };
    let mut samples = Vec::new();
    let mut spoken = Vec::new();
    let mut packets = Vec::new();
    let mut block = [0.0; BLOCK * 2];
    let mut noise = engine.noise();
    let (mut problem, mut noise_problem) = (None, None);
    let mut screen_sound = ScreenSound::default();
    while !control.stop.load(Ordering::Relaxed) {
        let deafened = control.deafened.load(Ordering::Relaxed);
        engine.set_deafened(deafened);
        // Someone who cannot hear the others should not be heard either.
        engine.set_muted(deafened || control.muted.load(Ordering::Relaxed));
        if let Some(volumes) = lock(&control.volumes).take() {
            engine.set_volumes(volumes);
        }
        if let Err(error) = engine.set_light(control.light.load(Ordering::Relaxed)) {
            problem = Some(format!("{error:#}"));
        }
        let wanted = *lock(&control.noise);
        if wanted != noise && (wanted != Noise::Strong || noise::is_ready()) {
            noise = wanted;
            noise_problem = None;
            if let Err(error) = engine.set_noise(noise) {
                let _ = engine.set_noise(Noise::Standard);
                noise_problem = Some(format!("Strong noise cancelling does not work here: {error:#}"));
            }
        }
        while let Ok((from, number, packet)) = incoming.try_recv() {
            engine.receive(from, number, packet);
        }
        samples.clear();
        io.capture(&mut engine, &mut samples);
        if let Err(error) = engine.capture(&samples, &mut spoken) {
            problem = Some(format!("{error:#}"));
        }
        for Spoken { number, packet, light } in spoken.drain(..) {
            let _ = outgoing.try_send((number, packet, light));
        }
        while let Ok((number, packet)) = screen.heard.try_recv() {
            engine.receive_screen_sound(number, packet);
        }
        let sharing = lock(&control.sharing).clone();
        if let Some(sound) = sharing {
            while let Ok(samples) = sound.try_recv() {
                if let Err(error) = screen_sound.encode(&samples, &mut packets) {
                    problem = Some(format!("{error:#}"));
                }
            }
            for packet in packets.drain(..) {
                let _ = screen.said.try_send(packet);
            }
        }
        let mut wanted = io.wanted(&mut engine);
        if wanted > 0 {
            for (asked, sound) in std::mem::take(&mut *lock(&control.chimes)) {
                if asked.elapsed() < CHIME_KEEPS {
                    engine.play(&sound);
                }
            }
            for (asked, sound) in std::mem::take(&mut *lock(&control.board)) {
                if asked.elapsed() < CHIME_KEEPS {
                    engine.play_board(&sound);
                }
            }
        }
        while wanted > 0 {
            if let Err(error) = engine.render(&mut block) {
                problem = Some(format!("{error:#}"));
                break;
            }
            io.play(&block);
            wanted = wanted.saturating_sub(BLOCK);
        }
        let status = Status {
            talking: engine.talking(),
            speakers: engine.speakers(),
            problem: io.problem().or(problem.clone()).or(noise_problem.clone()),
        };
        *lock(&control.status) = status;
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Real devices, reopened if they fail or are unplugged.
struct Devices {
    input: Option<String>,
    output: Option<String>,
    capture: Option<Capture>,
    playback: Option<Playback>,
    capture_problem: Option<String>,
    playback_problem: Option<String>,
    capture_retry: Instant,
    playback_retry: Instant,
    buffer: usize,
}

const RETRY: Duration = Duration::from_secs(2);

impl Devices {
    fn new(input: Option<String>, output: Option<String>) -> Self {
        let now = Instant::now();
        Self {
            input,
            output,
            capture: None,
            playback: None,
            capture_problem: None,
            playback_problem: None,
            capture_retry: now,
            playback_retry: now,
            buffer: MIN_BUFFER,
        }
    }
}

impl Io for Devices {
    fn capture(&mut self, engine: &mut Engine, into: &mut Vec<f32>) {
        if self.capture.as_ref().is_some_and(Capture::failed) {
            self.capture = None;
            engine.stop_capture();
        }
        if self.capture.is_none() && Instant::now() >= self.capture_retry {
            self.capture_retry = Instant::now() + RETRY;
            let opened = Capture::open(self.input.as_deref()).and_then(|capture| {
                engine.set_capture_rate(capture.rate)?;
                Ok(capture)
            });
            match opened {
                Ok(capture) => (self.capture, self.capture_problem) = (Some(capture), None),
                Err(error) => self.capture_problem = Some(format!("{error:#}")),
            }
        }
        if let Some(capture) = &self.capture {
            capture.read(into);
        }
    }

    fn wanted(&mut self, engine: &mut Engine) -> usize {
        if self.playback.as_ref().is_some_and(Playback::failed) {
            self.playback = None;
        }
        if self.playback.is_none() && Instant::now() >= self.playback_retry {
            self.playback_retry = Instant::now() + RETRY;
            match Playback::open(self.output.as_deref()) {
                Ok(playback) => (self.playback, self.playback_problem) = (Some(playback), None),
                Err(error) => self.playback_problem = Some(format!("{error:#}")),
            }
        }
        let Some(playback) = &self.playback else { return 0 };
        if playback.starved() {
            self.buffer = (self.buffer + BLOCK).min(MAX_BUFFER);
        }
        engine.set_echo_delay_ms((self.buffer / 48 + OTHER_DELAY_MS) as i32);
        self.buffer.saturating_sub(playback.queued())
    }

    fn play(&mut self, samples: &[f32]) {
        if let Some(playback) = &self.playback {
            playback.write(samples);
        }
    }

    fn problem(&self) -> Option<String> {
        self.capture_problem.clone().or_else(|| self.playback_problem.clone())
    }
}

/// Keeps real time without any hardware.
struct Test {
    started: Instant,
    captured: usize,
    played: usize,
}

impl Test {
    fn due(&self) -> usize {
        (self.started.elapsed().as_secs_f64() * f64::from(SAMPLE_RATE)) as usize
    }
}

impl Io for Test {
    fn capture(&mut self, _: &mut Engine, into: &mut Vec<f32>) {
        let due = self.due();
        into.extend((self.captured..due).map(|n| voice(n, SAMPLE_RATE)));
        self.captured = due;
    }

    fn wanted(&mut self, _: &mut Engine) -> usize {
        self.due().saturating_sub(self.played)
    }

    fn play(&mut self, samples: &[f32]) {
        self.played += samples.len() / 2;
    }

    fn problem(&self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADA: PeerId = [1; 32];
    const BO: PeerId = [2; 32];

    fn no_screen() -> ScreenLinks {
        ScreenLinks { heard: async_channel::unbounded().1, said: async_channel::unbounded().0 }
    }

    #[test]
    fn two_sessions_hear_each_other_until_one_mutes() {
        let (ada_out, from_ada) = async_channel::unbounded();
        let (to_ada, ada_in) = async_channel::unbounded();
        let (bo_out, from_bo) = async_channel::unbounded();
        let (to_bo, bo_in) = async_channel::unbounded();
        let ada = Session::start(Audio::Test, false, false, Noise::Strong, ada_in, ada_out, no_screen()).unwrap();
        let bo = Session::start(Audio::Test, false, false, Noise::Strong, bo_in, bo_out, no_screen()).unwrap();
        let pass_on = |for_ms: u64| {
            let until = Instant::now() + Duration::from_millis(for_ms);
            let mut from_ada_count = 0;
            while Instant::now() < until {
                while let Ok((number, packet, _)) = from_ada.try_recv() {
                    from_ada_count += 1;
                    to_bo.try_send((ADA, number, packet)).unwrap();
                }
                while let Ok((number, packet, _)) = from_bo.try_recv() {
                    to_ada.try_send((BO, number, packet)).unwrap();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            from_ada_count
        };
        // About 50 packets a second.
        let sent = pass_on(1200);
        assert!((30..80).contains(&sent), "sent {sent}");
        assert!(ada.status().talking);
        assert!(bo.status().speakers.contains(&ADA));
        assert!(ada.status().speakers.contains(&BO));
        ada.set_muted(true);
        pass_on(200);
        assert_eq!(pass_on(600), 0);
        assert!(!ada.status().talking);
        assert!(!bo.status().speakers.contains(&ADA));
        assert!(ada.status().speakers.contains(&BO), "muting does not deafen");
    }
}
