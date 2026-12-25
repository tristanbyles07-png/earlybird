//! Asks Windows for protections before anything else runs. None of them limits what the app can do.

use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories, SetDllDirectoryW};
use windows::Win32::System::Threading::{ProcessImageLoadPolicy, SetProcessMitigationPolicy};
use windows::core::w;

/// Of the parts of Windows that are loaded while we run, take those in its own folder first, and none from another
/// computer or from a place that programs without rights can write to.
const IMAGES: u32 = 0b111;

/// Someone else's file beside the program, such as one from a friend in the folder for downloads, must never be taken for
/// a part of Windows. For the parts needed from the start, the linker has seen to that: see `build.rs`.
pub fn start() {
    let images = IMAGES;
    // SAFETY: the name is a text that ends as Windows wants it, and the policy is one of 32 bits, as this kind is. Both
    // are only a help: where Windows refuses, everything still works.
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
        let _ = SetDllDirectoryW(w!(""));
        let _ = SetProcessMitigationPolicy(ProcessImageLoadPolicy, (&raw const images).cast(), size_of_val(&images));
    }
}
