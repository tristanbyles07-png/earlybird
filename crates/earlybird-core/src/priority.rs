//! Keeps calls and screens flowing while the PC is busy, as when a game is running.

use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
    PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetProcessInformation, SetThreadPriority,
    THREAD_PRIORITY_HIGHEST,
};

/// Puts this thread ahead of ordinary ones, which wait for up to 180 ms when a game keeps every core busy.
pub fn ahead_of_others() {
    // SAFETY: the handle stands for the calling thread and needs no closing. If this fails, nothing has changed.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
}

/// While one of these is held, waits end about when they should. Otherwise Windows rounds them up to 16 ms.
pub struct Punctual(());

impl Punctual {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        // Windows 11 is not to go back on it, nor to slow us down, while a game covers our window.
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
            StateMask: 0,
        };
        // SAFETY: `state` is what is asked for and outlives the call. Older versions of Windows refuse it, and do not need
        // it. The second is undone when this is dropped.
        unsafe {
            let size = size_of_val(&state) as u32;
            let _ = SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const state).cast(), size);
            timeBeginPeriod(1);
        }
        Self(())
    }
}

impl Drop for Punctual {
    fn drop(&mut self) {
        // SAFETY: it undoes the one above.
        unsafe { timeEndPeriod(1) };
    }
}
