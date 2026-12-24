//! A file in the chat, from one computer to the other: dragged in, shared, fetched and found on the disk. Run it with
//!
//! `cargo test -p earlybird --features driver --test files -- --ignored --nocapture`

mod desk;

use desk::{Desk, Shot, alike, pause, until};

const SIZE: (u32, u32) = (1100, 720);
/// The colour around the place to drop it.
/// Of the plain design, and of the one with the skies by night.
const ACCENTS: [[u8; 3]; 2] = [[0x58, 0x65, 0xF2], [0xFF, 0xD2, 0x7A]];

/// What the card of a file says about it.
fn card(desk: &Desk, name: &str) -> Option<String> {
    let start = format!("{name}: ");
    desk.select("role:article").iter().find_map(|card| card.label.strip_prefix(&start).map(str::to_owned))
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_file_is_dragged_into_the_chat() {
    let files = tempfile::tempdir().unwrap();
    let (film, downloads) = (files.path().join("film.bin"), files.path().join("Downloads"));
    std::fs::create_dir(&downloads).unwrap();
    let data: Vec<u8> = (0..300_000_000u64).map(|n| (n * 31 + n / 257) as u8).collect();
    std::fs::write(&film, &data).unwrap();
    let ada = Desk::open("files", "ada", SIZE, &[("EARLYBIRD_TEST_SHARE", film.display().to_string())]);
    let bo = Desk::open("files", "bo", SIZE, &[("EARLYBIRD_TEST_DOWNLOADS", downloads.display().to_string())]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.key("escape");
    ada.click("Channel general");
    pause(300);

    let chat = ada.part("chat").unwrap();
    let accent = |colour: [u8; 3]| ACCENTS.iter().any(|accent| alike(colour, *accent));
    let place_to_drop = |shot: &Shot| (0..2000).any(|n| accent(shot.at(&chat, f64::from(n) / 2000., 0.5)));
    assert!(!place_to_drop(&ada.picture("before")));
    ada.tell("move id:chat");
    ada.key("f9");
    until("she is shown where to drop it", || place_to_drop(&ada.picture("held")));
    ada.key("f10");
    until("she is asked", || ada.part("share").is_some());
    pause(300);
    ada.picture("asked");
    ada.key("enter");
    until("Ada shares it", || card(&ada, "film.bin").is_some_and(|about| about.ends_with("shared from this PC")));
    until("Bo can have it", || card(&bo, "film.bin").is_some_and(|about| about == "286 MB"));
    bo.press("download");
    until("it has arrived", || card(&bo, "film.bin").is_some_and(|about| about.ends_with("saved in Downloads")));
    bo.picture("arrived");
    assert!(std::fs::read(downloads.join("film.bin")).unwrap() == data);
}
