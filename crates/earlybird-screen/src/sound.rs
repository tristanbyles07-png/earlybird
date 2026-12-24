//! The computer's sound that goes with a share, through Windows' "process loopback": for a screen, what every program
//! plays; for a window, only its own program. Calls are left out (see `programs`), so voices aren't sent back to the
//! people who said them. Delivered as 48 kHz stereo, left and right in turn.

use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use async_channel::TrySendError;
use earlybird_core::priority::ahead_of_others;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::BLOB;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::SystemServices::MAXIMUM_WAIT_OBJECTS;
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, WaitForMultipleObjects};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, Interface as _, Owned, Ref, implement};

use crate::mf::Media;
use crate::mixer::Mixer;
use crate::programs::{self, Programs, Tap, Wanted};

const RATE: u32 = 48_000;

/// How often to look for programs that started or stopped. A call that starts is not let in for longer than this.
const LOOK: Duration = Duration::from_millis(500);
/// Once nothing has arrived for this long, nothing plays.
const QUIET: Duration = Duration::from_millis(60);

/// Sends chunks of sound until dropped.
pub(crate) struct Sound {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    problem: Arc<Mutex<Option<String>>>,
}

impl Sound {
    pub(crate) fn start(wanted: Wanted, chunks: async_channel::Sender<Vec<f32>>) -> Result<Self> {
        Self::start_in(unsafe { GetCurrentProcessId() }, wanted, programs::heard, chunks)
    }

    /// `me` is the program whose call is to be left out, and `heard` finds the programs that may play something.
    pub(crate) fn start_in(
        me: u32,
        wanted: Wanted,
        heard: Heard,
        chunks: async_channel::Sender<Vec<f32>>,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let problem = Arc::new(Mutex::new(None));
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new().name("earlybird-share-sound".into()).spawn({
            let (stop, problem) = (stop.clone(), problem.clone());
            move || {
                ahead_of_others();
                if wanted == Wanted::Tone {
                    let _ = ready.send(Ok(()));
                    return tone(&chunks, &stop);
                }
                let recording = match Recording::start(me, wanted, heard) {
                    Ok(recording) => recording,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let _ = ready.send(Ok(()));
                if let Err(error) = recording.run(&chunks, &stop) {
                    *problem.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some(format!("The computer's sound stopped being shared: {error:#}"));
                }
            }
        })?;
        let sound = Self { stop, thread: Some(thread), problem };
        started.recv().map_err(|_| anyhow!("sound capture stopped before it started"))??;
        Ok(sound)
    }

    /// Why the sound stopped by itself.
    pub(crate) fn problem(&self) -> Option<String> {
        self.problem.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A 440 Hz tone, paced like real sound.
fn tone(chunks: &async_channel::Sender<Vec<f32>>, stop: &AtomicBool) {
    let started = Instant::now();
    let mut sent = 0u64;
    while !stop.load(Ordering::Relaxed) {
        let due = (started.elapsed().as_secs_f64() * f64::from(RATE)) as u64;
        if due >= sent + u64::from(RATE / 100) {
            let samples = (sent..due)
                .flat_map(|moment| {
                    let turns = (moment as f64 * 440.0 / f64::from(RATE)).fract() as f32;
                    let sample = (turns * std::f32::consts::TAU).sin() * 0.1;
                    [sample, sample]
                })
                .collect();
            if let Err(TrySendError::Closed(_)) = chunks.try_send(samples) {
                return;
            }
            sent = due;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

type Heard = fn() -> Result<Vec<u32>>;

/// Finds out what to listen to, again and again. It takes Windows a while to say what runs and plays, and the sound cannot
/// wait for that, so this has a thread of its own.
struct Lookout {
    /// Has it look at once. The thread ends when this is gone.
    again: mpsc::Sender<()>,
    found: mpsc::Receiver<Result<Vec<Tap>>>,
}

impl Lookout {
    fn start(me: u32, wanted: Wanted, heard: Heard) -> Result<Self> {
        let (again, asked) = mpsc::channel();
        let (sender, found) = mpsc::channel();
        std::thread::Builder::new().name("earlybird-share-lookout".into()).spawn(move || {
            let com = Media::start();
            let look = || {
                com.as_ref().map_err(|error| anyhow!("{error:#}"))?;
                let mut problem = None;
                let heard = || heard().map_err(|error| problem = Some(error)).unwrap_or_default();
                let taps = Programs::running()?.taps(wanted, me, heard);
                problem.map_or(Ok(taps), |error| Err(error.context("Windows does not say what plays")))
            };
            while sender.send(look()).is_ok() && asked.recv_timeout(LOOK) != Err(RecvTimeoutError::Disconnected) {}
        })?;
        Ok(Self { again, found })
    }
}

/// Everything being listened to. Fields drop in this order: the audio objects, then COM.
struct Recording {
    lookout: Lookout,
    taps: Vec<(Tap, Loopback)>,
    mixer: Mixer<Tap>,
    _com: Media,
}

impl Recording {
    fn start(me: u32, wanted: Wanted, heard: Heard) -> Result<Self> {
        let com = Media::start()?;
        let lookout = Lookout::start(me, wanted, heard)?;
        let first = lookout.found.recv()??;
        let mut recording = Self { lookout, taps: Vec::new(), mixer: Mixer::new(), _com: com };
        recording.listen_to(&first)?;
        Ok(recording)
    }

    /// Only to these from now on.
    fn listen_to(&mut self, taps: &[Tap]) -> Result<()> {
        self.taps.retain(|(tap, _)| taps.contains(tap));
        for tap in taps {
            if self.taps.iter().any(|(open, _)| open == tap) {
                continue;
            }
            match Loopback::open(*tap) {
                Ok(loopback) => self.taps.push((*tap, loopback)),
                // One of several may have closed meanwhile.
                Err(error) if taps.len() == 1 => return Err(error),
                Err(_) => {}
            }
        }
        self.mixer.keep(taps);
        Ok(())
    }

    fn run(mut self, chunks: &async_channel::Sender<Vec<f32>>, stop: &AtomicBool) -> Result<()> {
        let mut heard = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            match self.lookout.found.try_recv() {
                Ok(taps) => self.listen_to(&taps?)?,
                Err(TryRecvError::Empty) => {}
                // A call could start unnoticed.
                Err(TryRecvError::Disconnected) => return Err(anyhow!("nothing says what plays any more")),
            }
            // Nothing arrives while nothing plays, so don't wait for long.
            let events: Vec<_> =
                self.taps.iter().take(MAXIMUM_WAIT_OBJECTS as usize).map(|(_, one)| *one.event).collect();
            if events.is_empty() {
                std::thread::sleep(QUIET);
            } else {
                unsafe { WaitForMultipleObjects(&events, false, QUIET.as_millis() as u32) };
            }
            let (mixer, mut gone) = (&mut self.mixer, Vec::new());
            for (tap, loopback) in &self.taps {
                let read = loopback.read(|samples| {
                    mixer.push(*tap, samples);
                    heard = Instant::now();
                });
                if read.is_err() {
                    gone.push(*tap);
                }
            }
            if !gone.is_empty() {
                // Looking has it opened again, or says why that does not work.
                self.taps.retain(|(tap, _)| !gone.contains(tap));
                let _ = self.lookout.again.send(());
            }
            let quiet = heard.elapsed() >= QUIET;
            while let Some(mixed) = self.mixer.next(quiet) {
                if let Err(TrySendError::Closed(_)) = chunks.try_send(mixed) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

struct Loopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: Owned<windows::Win32::Foundation::HANDLE>,
}

impl Loopback {
    fn open(tap: Tap) -> Result<Self> {
        let client = activate(tap)?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: 2,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let flags =
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM;
        unsafe {
            // A buffer of 200 ms, in units of 100 ns.
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &format, None)?;
            let event = Owned::new(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(*event)?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self { client, capture, event })
        }
    }

    /// Passes on what has arrived.
    fn read(&self, mut take: impl FnMut(&[f32])) -> Result<()> {
        while unsafe { self.capture.GetNextPacketSize()? } > 0 {
            let (mut data, mut moments, mut flags) = (std::ptr::null_mut(), 0, 0);
            unsafe { self.capture.GetBuffer(&mut data, &mut moments, &mut flags, None, None)? };
            let length = moments as usize * 2;
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                take(&vec![0.0; length]);
            } else {
                // SAFETY: the buffer holds `moments` pairs of 32-bit samples until it is released.
                take(unsafe { std::slice::from_raw_parts(data.cast::<f32>(), length) });
            }
            unsafe { self.capture.ReleaseBuffer(moments)? };
        }
        Ok(())
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// Asks Windows for an audio client that hears the chosen programs.
fn activate(tap: Tap) -> Result<IAudioClient> {
    let (process, mode) = match tap {
        Tap::Only(process) => (process, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE),
        Tap::AllBut(process) => (process, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE),
    };
    // Boxed so it can be left behind if Windows is still reading it when we give up.
    let mut params = Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: mode,
            },
        },
    });
    // The variant only borrows the parameters. Dropping it would free them with PropVariantClear, so it never is.
    let variant = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: (&raw mut *params).cast(),
                    },
                },
            }),
        },
    });
    let (done, finished) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(done).into();
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*variant),
            &handler,
        )
    }
    .context("Windows cannot capture one program's sound (Windows 10 version 2004 or newer is needed)")?;
    if finished.recv_timeout(Duration::from_secs(5)).is_err() {
        Box::leak(params);
        return Err(anyhow!("Windows did not start capturing sound"));
    }
    let mut result = HRESULT(0);
    let mut interface = None;
    unsafe { operation.GetActivateResult(&mut result, &mut interface)? };
    result.ok().context("Windows would not capture sound")?;
    Ok(interface.context("Windows gave no audio client")?.cast()?)
}
