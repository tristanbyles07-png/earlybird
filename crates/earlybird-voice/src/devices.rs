//! Microphones and speakers, through the system's audio interface.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, ErrorKind, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};

use crate::SAMPLE_RATE;

pub struct DeviceInfo {
    /// Stays the same across restarts, for remembering a choice.
    pub id: String,
    pub name: String,
}

pub fn input_devices() -> Vec<DeviceInfo> {
    cpal::default_host().input_devices().map_or_else(|_| Vec::new(), describe)
}

pub fn output_devices() -> Vec<DeviceInfo> {
    cpal::default_host().output_devices().map_or_else(|_| Vec::new(), describe)
}

/// The id of the microphone that is used if this one is chosen, or none. It is not opened.
pub fn microphone(chosen: Option<&str>) -> Option<String> {
    Some(pick(chosen, true).ok()?.id().ok()?.to_string())
}

fn describe(devices: impl Iterator<Item = Device>) -> Vec<DeviceInfo> {
    devices
        .filter_map(|d| {
            Some(DeviceInfo { id: d.id().ok()?.to_string(), name: d.description().ok()?.name().to_owned() })
        })
        .collect()
}

/// The chosen device, or the system's default if none was chosen or the chosen
/// one is unplugged.
fn pick(chosen: Option<&str>, input: bool) -> Result<Device> {
    let host = cpal::default_host();
    if let Some(id) = chosen.and_then(|id| id.parse().ok())
        && let Some(device) = host.device_by_id(&id)
    {
        return Ok(device);
    }
    if input {
        host.default_input_device().context("no microphone found")
    } else {
        host.default_output_device().context("no speakers found")
    }
}

type Queue = Arc<Mutex<VecDeque<f32>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn on_error(failed: &Arc<AtomicBool>) -> impl FnMut(cpal::Error) + Send + 'static {
    let failed = failed.clone();
    move |error| {
        // These are passing glitches, or the stream following a new default.
        if !matches!(error.kind(), ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied) {
            failed.store(true, Ordering::Relaxed);
        }
    }
}

/// A running microphone. It stops when dropped.
pub(crate) struct Capture {
    _stream: Stream,
    queue: Queue,
    failed: Arc<AtomicBool>,
    pub rate: u32,
    /// Which one it is. Not always the one chosen, as that may be unplugged.
    pub id: Option<String>,
}

impl Capture {
    pub fn open(chosen: Option<&str>) -> Result<Self> {
        let capture = Self::ready(chosen)?;
        capture._stream.play().context("cannot start the microphone")?;
        Ok(capture)
    }

    /// Opened but not started: nothing is recorded yet.
    fn ready(chosen: Option<&str>) -> Result<Self> {
        let device = pick(chosen, true)?;
        let id = device.id().ok().map(|id| id.to_string());
        let supported = device.default_input_config().context("cannot use the microphone")?;
        let config = supported.config();
        let (queue, failed) = (Queue::default(), Arc::default());
        let stream = match supported.sample_format() {
            SampleFormat::F32 => input::<f32>(&device, config, &queue, &failed),
            SampleFormat::I16 => input::<i16>(&device, config, &queue, &failed),
            SampleFormat::I32 => input::<i32>(&device, config, &queue, &failed),
            SampleFormat::U16 => input::<u16>(&device, config, &queue, &failed),
            other => bail!("the microphone uses a format Earlybird cannot read ({other})"),
        }?;
        Ok(Self { _stream: stream, queue, failed, rate: config.sample_rate, id })
    }

    /// Moves what was captured since last time onto `into`.
    pub fn read(&self, into: &mut Vec<f32>) {
        into.extend(lock(&self.queue).drain(..));
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}

fn input<T: SizedSample>(
    device: &Device,
    config: StreamConfig,
    queue: &Queue,
    failed: &Arc<AtomicBool>,
) -> Result<Stream>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let queue = queue.clone();
    // Never hold more than a second.
    let limit = config.sample_rate as usize;
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data, _| {
                let mut queue = lock(&queue);
                for frame in data.chunks_exact(channels) {
                    let sum: f32 = frame.iter().map(|s| f32::from_sample(*s)).sum();
                    queue.push_back(sum / channels as f32);
                }
                let extra = queue.len().saturating_sub(limit);
                queue.drain(..extra);
            },
            on_error(failed),
            None,
        )
        .context("cannot open the microphone")
}

/// Running speakers, fed 48 kHz stereo (left and right in turn). They stop when dropped.
pub(crate) struct Playback {
    _stream: Stream,
    queue: Queue,
    failed: Arc<AtomicBool>,
    /// Set when the speakers wanted more than we had.
    starved: Arc<AtomicBool>,
}

impl Playback {
    pub fn open(chosen: Option<&str>) -> Result<Self> {
        let device = pick(chosen, false)?;
        let default = device.default_output_config().context("cannot use the speakers")?;
        // Windows converts to the speakers' own rate for us.
        let config = StreamConfig {
            channels: default.channels(),
            sample_rate: SAMPLE_RATE,
            buffer_size: cpal::BufferSize::Default,
        };
        let (queue, failed, starved) = (Queue::default(), Arc::default(), Arc::default());
        let stream = match default.sample_format() {
            SampleFormat::F32 => output::<f32>(&device, config, &queue, &failed, &starved),
            SampleFormat::I16 => output::<i16>(&device, config, &queue, &failed, &starved),
            SampleFormat::I32 => output::<i32>(&device, config, &queue, &failed, &starved),
            SampleFormat::U16 => output::<u16>(&device, config, &queue, &failed, &starved),
            other => bail!("the speakers use a format Earlybird cannot write ({other})"),
        }?;
        stream.play().context("cannot start the speakers")?;
        Ok(Self { _stream: stream, queue, failed, starved })
    }

    /// Moments of sound still waiting (a left and a right sample each).
    pub fn queued(&self) -> usize {
        lock(&self.queue).len() / 2
    }

    pub fn write(&self, samples: &[f32]) {
        lock(&self.queue).extend(samples);
    }

    /// Whether the speakers ran out since this was last asked.
    pub fn starved(&self) -> bool {
        self.starved.swap(false, Ordering::Relaxed)
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}

/// Joins up sound that runs out and starts again, where a sudden stop would click.
#[derive(Default)]
struct Join {
    /// What was last played (left and right).
    last: [f32; 2],
    /// What it is still fading out from.
    tail: [f32; 2],
    /// How far up the sound is, from 0 to 1.
    volume: f32,
}

impl Join {
    fn next(&mut self, sound: Option<[f32; 2]>) -> [f32; 2] {
        if sound.is_some() {
            // Fully up in 5 ms.
            self.volume = (self.volume + 1.0 / 240.0).min(1.0);
        } else if self.volume > 0.0 {
            (self.tail, self.volume) = (self.last, 0.0);
        }
        let sound = sound.unwrap_or_default();
        for side in 0..2 {
            // Down by half every 1.4 ms.
            self.tail[side] *= 0.99;
            self.last[side] = sound[side] * self.volume + self.tail[side];
        }
        self.last
    }
}

fn output<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: StreamConfig,
    queue: &Queue,
    failed: &Arc<AtomicBool>,
    starved: &Arc<AtomicBool>,
) -> Result<Stream> {
    let channels = usize::from(config.channels).max(1);
    let (queue, starved) = (queue.clone(), starved.clone());
    let mut begun = false;
    let mut join = Join::default();
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _| {
                let mut queue = lock(&queue);
                for frame in data.chunks_mut(channels) {
                    let pair = queue.pop_front().zip(queue.pop_front()).map(<[f32; 2]>::from);
                    begun |= pair.is_some();
                    if begun && pair.is_none() {
                        starved.store(true, Ordering::Relaxed);
                    }
                    let [left, right] = join.next(pair);
                    if channels == 1 {
                        frame[0] = T::from_sample((left + right) / 2.0);
                        continue;
                    }
                    // Front left and right; any surround channels stay quiet.
                    for (n, out) in frame.iter_mut().enumerate() {
                        *out = match n {
                            0 => T::from_sample(left),
                            1 => T::from_sample(right),
                            _ => T::EQUILIBRIUM,
                        };
                    }
                }
            },
            on_error(failed),
            None,
        )
        .context("cannot open the speakers")
}

/// These use this computer's real devices, so they only run when asked for.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{Audio, Engine, ScreenLinks, Session};

    #[test]
    fn running_out_of_sound_does_not_click() {
        let mut join = Join::default();
        let (mut last, mut most) = (0.0f32, 0.0f32);
        for n in 0..9_600 {
            let sample = (n as f32 * 200.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin() * 0.5;
            // Runs out at the top of a wave, comes back, and runs out again before it is fully up.
            let gone = (3_060..4_000).contains(&n) || (4_100..4_200).contains(&n);
            let [left, right] = join.next((!gone).then_some([sample, -sample]));
            assert_eq!(left, -right);
            most = most.max((left - last).abs());
            last = left;
        }
        // The wave itself moves by up to 0.013 from one sample to the next. Stopping dead would jump by 0.5.
        assert!(most < 0.02, "jumped by {most}");
    }

    #[test]
    #[ignore = "needs audio devices; opens them without recording"]
    fn the_devices_here_can_be_opened() {
        for device in input_devices() {
            let capture = Capture::ready(Some(&device.id)).and_then(|c| Engine::new(c.rate).map(|_| c.rate));
            println!("microphone {}: {capture:?}", device.name);
            assert!(capture.is_ok());
        }
        for device in output_devices() {
            let played = Playback::open(Some(&device.id)).map(|playback| {
                playback.write(&vec![0.0; 2 * SAMPLE_RATE as usize]);
                std::thread::sleep(Duration::from_millis(600));
                (SAMPLE_RATE as usize - playback.queued(), playback.failed())
            });
            println!("speakers {}: (samples of silence taken, failed) {played:?}", device.name);
        }
        let playback = Playback::open(None).unwrap();
        playback.write(&vec![0.0; SAMPLE_RATE as usize]);
        std::thread::sleep(Duration::from_millis(900));
        assert!(playback.queued() == 0 && !playback.failed() && playback.starved());
    }

    /// The default microphone, or the one whose name contains
    /// `EARLYBIRD_TEST_MIC`.
    #[test]
    #[ignore = "records a few seconds from a microphone"]
    fn the_microphone_delivers_sound() {
        let id = std::env::var("EARLYBIRD_TEST_MIC").ok().map(|wanted| {
            input_devices().into_iter().find(|d| d.name.contains(&wanted)).expect("no such microphone").id
        });
        let capture = Capture::open(id.as_deref()).unwrap();
        std::thread::sleep(Duration::from_secs(1));
        let mut heard = Vec::new();
        capture.read(&mut heard);
        let loudest = heard.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        println!("{} samples at {} Hz, loudest {loudest:.3}", heard.len(), capture.rate);
        assert!(!capture.failed() && heard.len() > capture.rate as usize / 2);
        drop(capture);

        // The same microphone through a whole call's audio thread.
        let (_to_us, incoming) = async_channel::unbounded();
        let (outgoing, sent) = async_channel::unbounded();
        let audio = Audio::Devices { input: id, output: None };
        let screen = ScreenLinks { heard: async_channel::unbounded().1, said: async_channel::unbounded().0 };
        let session = Session::start(audio, false, false, crate::Noise::Strong, incoming, outgoing, screen).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        println!("call: {:?}, {} packets to send", session.status(), sent.len());
        assert_eq!(session.status().problem, None);
    }
}
