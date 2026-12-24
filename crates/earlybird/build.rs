//! Puts the crow on the program file and its window, and its name and version where Windows shows them.

fn main() {
    println!("cargo:rerun-if-changed=assets/crow.ico");
    let numbers = ["MAJOR", "MINOR", "PATCH"].map(|part| {
        let number = std::env::var(format!("CARGO_PKG_VERSION_{part}")).unwrap();
        format!("{part}={number}")
    });
    embed_resource::compile("assets/earlybird.rc", numbers).manifest_required().unwrap();
}
