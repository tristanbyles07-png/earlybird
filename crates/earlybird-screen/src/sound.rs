//! The computer's sound that goes with a share, through Windows' "process loopback": for a screen, what every program
//! but Earlybird plays (so voices aren't sent back to the people who said them); for a window, only its own program.
//! Delivered as 48 kHz stereo, left and right in turn.

use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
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
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, Interface as _, Owned, Ref, implement};

use crate::mf::Media;
use crate::sources::{Source, program_of};

const RATE: u32 = 48_000;

/// Which sound to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tap {
    /// What this program and those it started play.
    Only(u32),
    /// Everything except what this program and those it started play.
    AllBut(u32),
    /// A quiet made-up tone, for the test pattern.
    Tone,
}

impl Tap {
    pub(crate) fn of(source: &Source) -> Self {
        match source {
            Source::Screen { .. } => Tap::AllBut(unsafe { GetCurrentProcessId() }),
            Source::Window { handle, .. } => Tap::Only(program_of(*handle)),
            Source::Pattern => Tap::Tone,
        }
    }
}

/// Sends chunks of sound until dropped.
pub(crate) struct Sound {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    problem: Arc<Mutex<Option<String>>>,
}

impl Sound {
    pub(crate) fn start(tap: Tap, chunks: async_channel::Sender<Vec<f32>>) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let problem = Arc::new(Mutex::new(None));
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new().name("earlybird-share-sound".into()).spawn({
            let (stop, problem) = (stop.clone(), problem.clone());
            move || {
                ahead_of_others();
                if tap == Tap::Tone {
                    let _ = ready.send(Ok(()));
                    return tone(&chunks, &stop);
                }
                let recording = match Loopback::open(tap) {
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

/// Fields drop in this order: the audio objects, then COM.
struct Loopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: Owned<windows::Win32::Foundation::HANDLE>,
    _com: Media,
}

impl Loopback {
    fn open(tap: Tap) -> Result<Self> {
        let com = Media::start()?;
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
            Ok(Self { client, capture, event, _com: com })
        }
    }

    fn run(&self, chunks: &async_channel::Sender<Vec<f32>>, stop: &AtomicBool) -> Result<()> {
        unsafe { self.client.Start()? };
        while !stop.load(Ordering::Relaxed) {
            // Nothing arrives while nothing plays, so don't wait for long.
            unsafe { WaitForSingleObject(*self.event, 50) };
            while unsafe { self.capture.GetNextPacketSize()? } > 0 {
                let (mut data, mut moments, mut flags) = (std::ptr::null_mut(), 0, 0);
                unsafe { self.capture.GetBuffer(&mut data, &mut moments, &mut flags, None, None)? };
                let length = moments as usize * 2;
                let samples = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    vec![0.0; length]
                } else {
                    // SAFETY: the buffer holds `moments` pairs of 32-bit samples until it is released.
                    unsafe { std::slice::from_raw_parts(data.cast::<f32>(), length) }.to_vec()
                };
                unsafe { self.capture.ReleaseBuffer(moments)? };
                if let Err(TrySendError::Closed(_)) = chunks.try_send(samples) {
                    return Ok(());
                }
            }
        }
        unsafe { self.client.Stop()? };
        Ok(())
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
        Tap::Tone => return Err(anyhow!("the test tone needs no capture")),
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
