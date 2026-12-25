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
    let beside = || {
        let [name, button] = ["file-name", "download"].map(|id| bo.part(id).unwrap());
        (name.width, button.top < name.top + name.height)
    };
    assert!(beside().1, "there is room for the button beside the name");
    // As narrow as a chat gets, which is about as narrow as beside a stream.
    bo.key("ctrl-shift-o");
    until("the chat has a window of its own", || bo.windows() == 2);
    bo.turn_to(1);
    bo.tell("resize 380 500");
    until("it is there as well", || bo.part("file-name").is_some());
    pause(400);
    bo.picture("narrow");
    let (room, is_beside) = beside();
    assert!(room >= 150. && !is_beside, "only {room} is left for the name");
    bo.turn_to(0);
    bo.press("download");
    until("it has arrived", || card(&bo, "film.bin").is_some_and(|about| about.ends_with("saved in Downloads")));
    bo.picture("arrived");
    assert!(std::fs::read(downloads.join("film.bin")).unwrap() == data);
}

/// Whether the line under the message box says this.
fn says(desk: &Desk, text: &str) -> bool {
    desk.part("where-it-is").is_some_and(|line| line.label == text)
}

#[test]
#[ignore = "opens windows on this desktop"]
fn what_is_said_and_shared_waits_for_someone_who_is_away() {
    let files = tempfile::tempdir().unwrap();
    let (trip, downloads, mailbox) =
        (files.path().join("trip.bin"), files.path().join("Downloads"), files.path().join("mailbox"));
    std::fs::create_dir(&downloads).unwrap();
    std::fs::create_dir(&mailbox).unwrap();
    let data: Vec<u8> = (0..20_000_000u64).map(|n| (n * 31 + n / 257) as u8).collect();
    std::fs::write(&trip, &data).unwrap();
    let settings = [
        ("EARLYBIRD_TEST_MAILBOX", mailbox.display().to_string()),
        ("EARLYBIRD_TEST_SHARE", trip.display().to_string()),
        ("EARLYBIRD_TEST_DOWNLOADS", downloads.display().to_string()),
    ];
    let ada = Desk::open("mailbox", "ada", SIZE, &settings);
    let bo = Desk::open("mailbox", "bo", SIZE, &settings);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.key("escape");
    ada.click("Channel general");
    let bo = bo.close();

    ada.write("see you at the pier");
    ada.key("enter");
    until("she is told to stay", || says(&ada, "Not in the mailbox yet. Keep Earlybird open."));
    ada.picture("not-yet");
    until("she may go", || !says(&ada, "Not in the mailbox yet. Keep Earlybird open."));
    ada.tell("move id:chat");
    ada.key("f9");
    ada.key("f10");
    until("she is asked", || ada.part("share").is_some());
    pause(300);
    ada.key("enter");
    let waits = "19.1 MB · waiting for Bo in the mailbox. You can close Earlybird.";
    until("it is in the mailbox", || card(&ada, "trip.bin").is_some_and(|about| about == waits));
    ada.picture("left");
    ada.close();

    let bo = Desk::open_with(bo, "mailbox", "bo-again", SIZE, &settings);
    bo.go_to("Friends");
    until("the file is here", || card(&bo, "trip.bin").is_some_and(|about| about == "19.1 MB · here on this PC"));
    bo.picture("here");
    bo.press("save");
    until("it is saved", || card(&bo, "trip.bin").is_some_and(|about| about.ends_with("saved in Downloads")));
    assert!(std::fs::read(downloads.join("trip.bin")).unwrap() == data);
    bo.key("ctrl-,");
    until("the settings open", || bo.shows("While you are away"));
    bo.click("While you are away");
    until("the switches are there", || bo.shows("Leave things in the mailbox"));
    pause(300);
    bo.picture("settings");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_picture_is_pasted_and_seen_by_both() {
    let files = tempfile::tempdir().unwrap();
    let (sky, downloads) = (files.path().join("copied.png"), files.path().join("Downloads"));
    std::fs::create_dir(&downloads).unwrap();
    let picture = image::RgbImage::from_fn(1600, 900, |x, y| image::Rgb([(x / 7) as u8, (y / 4) as u8, 180]));
    picture.save(&sky).unwrap();
    let settings = [
        ("EARLYBIRD_TEST_SHARE", sky.display().to_string()),
        ("EARLYBIRD_TEST_DOWNLOADS", downloads.display().to_string()),
    ];
    let ada = Desk::open("pasted", "ada", SIZE, &settings);
    let bo = Desk::open("pasted", "bo", SIZE, &settings[1..]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.key("escape");
    ada.click("Channel general");
    pause(300);

    let made = || std::fs::read_dir(&downloads).unwrap().count();
    ada.key("f8");
    until("she is asked", || ada.part("share").is_some());
    pause(600);
    ada.picture("asked");
    assert_eq!(made(), 1, "it has become a file");
    ada.key("escape");
    until("she changes her mind", || ada.part("share").is_none());
    until("nothing is left of it", || made() == 0);
    pause(300);
    ada.key("f8");
    until("she is asked again", || ada.part("share").is_some());
    pause(300);
    ada.key("enter");

    let shown = |desk: &Desk| {
        let all = std::fs::read_dir(&downloads).unwrap().flatten();
        all.map(|file| format!("Picture {}", file.file_name().to_string_lossy())).find(|name| desk.shows(name))
    };
    until("Ada sees it", || shown(&ada).is_some());
    assert_eq!(made(), 1);
    if bo.part("download").is_some() {
        bo.press("download");
    }
    until("Bo sees it", || shown(&bo).is_some());
    pause(300);
    ada.picture("shared");
    bo.picture("seen");
    bo.click(&shown(&bo).unwrap());
    until("it is large", || bo.part("large-picture").is_some());
    pause(700);
    bo.picture("large");
}
