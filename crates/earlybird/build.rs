//! Puts the crow on the program file and its window, and its name and version where Windows shows them.

fn main() {
    println!("cargo:rerun-if-changed=assets/crow.ico");
    let numbers = ["MAJOR", "MINOR", "PATCH"].map(|part| {
        let number = std::env::var(format!("CARGO_PKG_VERSION_{part}")).unwrap();
        format!("{part}={number}")
    });
    // Windows takes its own files only from its own folder, never from beside the program. That is often the folder for
    // downloads, where someone else's file could wait under such a name.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    // These load more as soon as they are there, and would do so before `guard.rs` can say where from. So they are loaded
    // once they are used. Every Windows has them.
    for part in ["advapi32", "d3d11", "dxgi"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{part}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    embed_resource::compile("assets/earlybird.rc", numbers).manifest_required().unwrap();
}
