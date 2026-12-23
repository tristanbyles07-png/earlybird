//! Keeps sound flowing while the PC is busy.

use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};

/// Puts this thread ahead of ordinary ones, as the system's own sound threads are. Meant for one that does very little,
/// very often: with every core kept busy, an ordinary thread woke up to 180 ms late, and one put ahead was never late.
pub(crate) fn ahead_of_the_rest() {
    // SAFETY: the handle stands for the calling thread and needs no closing. If this fails, nothing has changed.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
}
