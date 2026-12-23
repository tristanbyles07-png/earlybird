//! Puts the crow on the program file and its window.

fn main() {
    println!("cargo:rerun-if-changed=assets/crow.ico");
    embed_resource::compile("assets/earlybird.rc", embed_resource::NONE).manifest_required().unwrap();
}
