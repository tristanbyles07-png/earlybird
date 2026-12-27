//! What each person sets for themselves, on screen: themes and sounds. Run it with
//!
//! `cargo test -p earlybird --features driver --test looks -- --ignored --nocapture --test-threads=1`

mod desk;

use std::fs::File;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use desk::{Desk, Found, Shot, alike, pause, until};
use earlybird_core::Node;
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, Rgba, RgbaImage};
use tempfile::TempDir;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const SIZE: (u32, u32) = (1200, 780);

fn open_settings(desk: &Desk, page: &str) {
    desk.key("ctrl-,");
    until("the settings open", || desk.shows(page));
    desk.click(page);
    until("the page opens", || desk.shows(&format!("Settings: {page}")));
}

/// Turns to the plain design, the only one with themes.
fn plainly(desk: &Desk) {
    if desk.in_skies() {
        open_settings(desk, "Look");
        desk.click("Simple");
        until("it looks simple", || desk.shows("Simple, in use"));
        desk.key("escape");
        pause(300);
    }
}

#[test]
#[ignore = "opens two copies of the app on the desktop"]
fn a_theme_is_made_and_sent_to_a_friend() {
    let folder = TempDir::new().unwrap();
    let file = folder.path().join("Sea.earlybird-theme");
    let to_folder = ("EARLYBIRD_TEST_SHARE", folder.path().display().to_string());
    let ada = Desk::open("looks", "ada", SIZE, &[to_folder]);
    ada.go_by("Ada");
    let page = |desk: &Desk, name: &str| {
        let whole = desk::Found { width: 1200., height: 780., ..Default::default() };
        // Beside the pictures in the middle of the home page.
        desk.picture(name).at(&whole, 0.95, 0.9)
    };
    plainly(&ada);
    assert!(alike(page(&ada, "dark"), [0x31, 0x33, 0x38]));

    open_settings(&ada, "Look");
    ada.picture("chooser");
    ada.click("Paper");
    pause(200);
    ada.picture("chooser-in-paper");
    ada.key("escape");
    pause(300);
    assert!(alike(page(&ada, "paper"), [0xFB, 0xF6, 0xEC]));

    // One of her own, from Paper.
    open_settings(&ada, "Look");
    ada.click("Make your own");
    until("the editor opens", || ada.shows("Save and use it"));
    pause(300);
    ada.write("Sea");
    ada.picture("editor");
    // One of the picker's two pages, so it is there while the picker is open.
    let picking = || ada.shows("HSLA");
    ada.click("Messages");
    until("the picker opens", picking);
    ada.picture("picker");
    ada.key("escape");
    until("the picker closes", || !picking());
    assert!(ada.shows("Save and use it"), "only the picker closes");
    // Black behind black words is warned of, and refused.
    let row = ada.select("label:\"Messages\"").pop().unwrap();
    let pick = |right: f64, down: f64| {
        ada.click("Messages");
        until("the picker opens", picking);
        ada.tell(&format!("click {} {}", row.left + right, row.top + down));
        pause(200);
    };
    pick(-10., 157.);
    until("it is said to be hard to read", || ada.part("look-problem").is_some());
    ada.click("Save and use it");
    pause(300);
    let problem = ada.part("look-problem").unwrap().label;
    assert!(problem.contains("cannot be seen"), "{problem}");
    ada.picture("black-on-black");
    // The lightest of the yellows is fine.
    pick(230., 229.);
    until("nothing is wrong any more", || ada.part("look-problem").is_none());
    ada.click("A dark theme");
    ada.click("Save and use it");
    until("it is kept", || ada.shows("Change Sea"));
    ada.click("Save a file of Sea");
    until("there is a file", || file.exists());
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(!written.contains(r##""bg": "#FBF6EC""##), "{written}");
    let bg = written.split(r#""bg": ""#).nth(1).unwrap()[..7].to_owned();
    let changed = written.replace(&bg, "#CFE8F3").replace("\"Sea\"", "\"Deep sea\"");
    std::fs::write(&file, changed).unwrap();

    // Bo opens it. Once is enough.
    let from_file = ("EARLYBIRD_TEST_PICTURE", file.display().to_string());
    let bo = Desk::open("looks", "bo", SIZE, &[from_file]);
    bo.go_by("Bo");
    plainly(&bo);
    open_settings(&bo, "Look");
    bo.click("Open a theme file");
    until("Bo has it", || bo.shows("Change Deep sea"));
    bo.click("Open a theme file");
    pause(500);
    bo.click("Delete Deep sea");
    until("it was there once", || !bo.shows("Change Deep sea"));
    bo.click("Open a theme file");
    until("Bo has it again", || bo.shows("Change Deep sea"));
    bo.key("escape");
    pause(300);
    assert!(alike(page(&bo, "deep-sea"), [0xCF, 0xE8, 0xF3]));

    // One that nobody can read is not taken.
    std::fs::write(&file, r##"{"earlybird-theme":1,"name":"Fog","dark":true,"colours":{"text":"#313338"}}"##).unwrap();
    open_settings(&bo, "Look");
    bo.click("Open a theme file");
    pause(500);
    bo.picture("fog");
    assert!(!bo.shows("Change Fog"));
}

/// A second of a tone, as a WAV file: 48 kHz, one channel, 16 bits.
fn tone() -> Vec<u8> {
    let samples = (0..48_000).map(|n| ((n as f32 * 440. * std::f32::consts::TAU / 48_000.).sin() * 9000.) as i16);
    let data: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
    let mut file = b"RIFF".to_vec();
    file.extend((36 + data.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(48_000u32.to_le_bytes());
    file.extend(96_000u32.to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(data);
    file
}

#[test]
#[ignore = "opens two copies of the app on the desktop"]
fn sounds_are_picked_and_sent_to_a_friend() {
    let folder = TempDir::new().unwrap();
    let (wav, file) = (folder.path().join("croak.wav"), folder.path().join("Frogs.earlybird-sounds"));
    std::fs::write(&wav, tone()).unwrap();
    let path = |path: &std::path::Path| path.display().to_string();
    let settings = [("EARLYBIRD_TEST_PICTURE", path(&wav)), ("EARLYBIRD_TEST_SHARE", path(folder.path()))];
    let ada = Desk::open("sounds", "ada", SIZE, &settings);
    ada.go_by("Ada");
    open_settings(&ada, "Sounds");
    ada.click("Someone joins");
    until("Earlybird's own is played", || ada.said("chime: Join at 65%\n"));
    ada.click("Make your own");
    until("the editor opens", || ada.shows("Save and use them"));
    pause(300);
    ada.write("Frogs");
    ada.click("Save and use them");
    until("it needs a sound", || ada.part("sounds-problem").is_some());
    ada.click("Pick a file: Someone joins");
    until("there is a sound", || ada.shows("Use Earlybird's own: Someone joins"));
    ada.picture("editor");
    ada.click("Save and use them");
    until("it is kept", || ada.shows("Change Frogs"));
    pause(300);
    ada.click("Someone joins");
    until("hers is played", || ada.said("chime: Join at 65% from the pack\n"));
    ada.click("Someone leaves");
    until("the other is Earlybird's own", || ada.said("chime: Leave at 65%\n"));
    ada.picture("chooser");
    ada.click("Save a file of Frogs");
    until("there is a file", || file.exists());

    let bo = Desk::open("sounds", "bo", SIZE, &[("EARLYBIRD_TEST_PICTURE", path(&file))]);
    bo.go_by("Bo");
    open_settings(&bo, "Sounds");
    bo.click("Open a sound pack");
    until("Bo has it", || bo.shows("Change Frogs"));
    pause(300);
    bo.click("Someone joins");
    until("Bo hears it", || bo.said("chime: Join at 65% from the pack\n"));
    bo.click("Sounds of Earlybird");
    pause(300);
    bo.click("Someone joins");
    until("Bo is back to Earlybird's own", || bo.said("chime: Join at 65%\n"));
    // What is no pack is turned away.
    std::fs::write(&file, tone()).unwrap();
    bo.click("Delete Frogs");
    until("it is gone", || !bo.shows("Change Frogs"));
    bo.click("Open a sound pack");
    pause(500);
    assert!(!bo.shows("Change Frogs"));
}

#[test]
#[ignore = "opens a copy of the app on the desktop"]
fn a_profile_becomes_a_picture() {
    let folder = TempDir::new().unwrap();
    let file = folder.path().join("Ada on Earlybird.png");
    let ada = Desk::open("card", "ada", SIZE, &[("EARLYBIRD_TEST_SHARE", folder.path().display().to_string())]);
    ada.go_by("Ada");
    open_settings(&ada, "You");
    until("her code is there", || ada.part("friend-code").is_some());
    ada.picture("settings");
    ada.click("Save as a picture");
    until("there is a file", || file.exists());
    pause(300);
    let card = image::open(&file).unwrap().into_rgba8();
    assert_eq!(card.dimensions(), (680, 600));
    assert_eq!(card.get_pixel(0, 0).0[3], 0, "the corners are round");
    std::fs::copy(&file, ada.pictures.join("card.png")).unwrap();
}

/// Which view, by what is in the middle of its sky and on the ground below it.
fn is_dusk(shot: &Shot, place: &Found) -> bool {
    let [red, _, blue] = shot.at(place, 0.3, 0.4);
    red > 120 && red > blue + 20
}

#[test]
#[ignore = "opens two copies of the app on the desktop"]
fn a_name_a_status_and_a_view_are_changed_on_one_page() {
    let ada = Desk::open("you", "ada", SIZE, &[("EARLYBIRD_TEST_GAME", "Chess".to_owned())]);
    let bo = Desk::open("you", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.key("escape");

    ada.click("Your profile");
    until("her profile opens", || ada.part("set-status").is_some());
    pause(300);
    ada.press("set-status");
    until("the page opens", || ada.shows("Settings: You"));
    pause(300);
    // What is typed goes where it was asked for.
    ada.write("Down by the sea");
    ada.press("show-game");
    ada.scroll("Show the game I'm playing", 2000);
    pause(300);
    ada.click("Rooftops at dusk");
    until("it is chosen", || ada.shows("Rooftops at dusk, chosen"));
    ada.scroll("Rooftops at dusk, chosen", -2000);
    pause(300);
    let card = ada.part("banner-here").unwrap();
    assert!(is_dusk(&ada.picture("changed"), &card), "the card does not show it");
    ada.press("save-profile");
    until("it is saved", || ada.part("save-profile").is_some_and(|save| save.label == "Saved"));
    until("the picture looks the same", || is_dusk(&ada.picture("saved"), &card));
    assert!(ada.shows("Rooftops at dusk, chosen"));
    ada.key("escape");
    pause(300);
    ada.write("look at me");
    ada.key("enter");

    // Not from the list of members: there is a note over it for a while.
    until("Bo has it", || bo.shows("Ada: look at me"));
    bo.click("Profile of Ada");
    until("Bo sees her profile", || bo.part("profile").is_some());
    until("with what she wrote", || bo.shows("Down by the sea"));
    until("and what she plays", || bo.shows("Playing Chess"));
    until("with the view behind her photo", || {
        // It moves a little while it opens.
        let top = Found { height: 120., ..bo.part("profile").unwrap() };
        is_dusk(&bo.picture("ada"), &top)
    });
}

/// A GIF that is red and blue in turn.
fn blinking(file: &Path) {
    let mut encoder = GifEncoder::new(File::create(file).unwrap());
    encoder.set_repeat(Repeat::Infinite).unwrap();
    for colour in [[230, 20, 20, 255], [20, 20, 230, 255]] {
        let picture = RgbaImage::from_pixel(120, 120, Rgba(colour));
        let delay = Delay::from_saturating_duration(Duration::from_millis(400));
        encoder.encode_frame(Frame::from_parts(picture, 0, 0, delay)).unwrap();
    }
}

/// Whether it is seen in both of its colours, a part of the way across and down something.
fn blinks(desk: &Desk, name: &str, place: &Found, across: f64, down: f64) -> bool {
    let (mut red, mut blue) = (false, false);
    for _ in 0..12 {
        let [r, _, b] = desk.picture(name).at(place, across, down);
        red |= r > 150 && b < 100;
        blue |= b > 150 && r < 100;
        if red && blue {
            return true;
        }
        pause(130);
    }
    false
}

/// Whether its window is the one that Windows has in front.
fn in_front(desk: &Desk) -> bool {
    // SAFETY: a plain call.
    unsafe { GetForegroundWindow() == desk.window("Earlybird") }
}

#[test]
#[ignore = "opens a copy of the app on the desktop"]
fn the_photo_and_what_is_behind_it_are_changed_one_at_a_time() {
    let folder = TempDir::new().unwrap();
    let file = folder.path().join("blinking.gif");
    blinking(&file);
    let ada = Desk::open("one-at-a-time", "ada", SIZE, &[("EARLYBIRD_TEST_PICTURE", file.display().to_string())]);
    ada.go_by("Ada");
    open_settings(&ada, "You");
    until("her card is there", || ada.part("photo-here").is_some());
    pause(500);
    let (photo, banner) = (ada.part("photo-here").unwrap(), ada.part("banner-here").unwrap());
    // Beside the pencils, and on the half of the photo that is over the banner.
    let look = |name: &str| {
        let shot = ada.picture(name);
        (shot.at(&photo, 0.5, 0.15), shot.at(&banner, 0.6, 0.8))
    };
    let before = look("neither");
    // Until it shows, as any window that opens elsewhere can take the pointer away. What is compared is one picture.
    let point = |name: &str, (x, y): (f64, f64), shows: &dyn Fn(([u8; 3], [u8; 3])) -> bool| {
        let mut seen = before;
        until(&format!("it shows that it can be changed, {name}"), || {
            ada.tell(&format!("move {x} {y}"));
            pause(300);
            seen = look(name);
            shows(seen)
        });
        seen
    };
    let on_photo = (photo.left + photo.width * 0.5, photo.top + photo.height * 0.25);
    let seen = point("on-the-photo", on_photo, &|now| !alike(now.0, before.0));
    assert!(alike(seen.1, before.1), "what is behind the photo darkens with it");
    let on_banner = (banner.left + banner.width * 0.6, banner.top + banner.height * 0.3);
    let seen = point("behind-the-photo", on_banner, &|now| !alike(now.1, before.1));
    assert!(alike(seen.0, before.0), "the photo darkens with what is behind it");

    assert!(ada.part("remove-photo").is_none() && ada.part("remove-banner").is_none());
    ada.tell(&format!("click {} {}", on_photo.0, on_photo.1));
    until("she has a photo", || ada.part("remove-photo").is_some());
    pause(500);
    assert!(ada.part("remove-banner").is_none(), "the banner is changed with it");
}

/// A part with something that moves is drawn again by itself, without the colours of the server around it. It has to
/// know them. What Windows shows is looked at, as asking the app for a picture draws all of it.
#[test]
#[ignore = "opens a copy of the app on the desktop"]
fn what_moves_keeps_the_colours_of_its_server() {
    let folder = TempDir::new().unwrap();
    let file = folder.path().join("blinking.gif");
    blinking(&file);
    let ada = Desk::open(
        "keeps-colours",
        "ada",
        SIZE,
        &[
            ("EARLYBIRD_TEST_PICTURE", file.display().to_string()),
            ("EARLYBIRD_DESIGN", "simple".to_owned()),
            ("EARLYBIRD_LIST", "kept".to_owned()),
            ("EARLYBIRD_COLOURS", "on".to_owned()),
        ],
    );
    ada.go_by("Ada");
    ada.add("add-create");
    ada.write("Friends");
    ada.key("enter");
    until("the server is open", || ada.shows("Channel general"));
    open_settings(&ada, "You");
    until("her card is there", || ada.part("photo-here").is_some());
    ada.press("change-photo");
    until("it is chosen", || ada.part("remove-photo").is_some());
    ada.press("save-profile");
    until("it is saved", || ada.part("save-profile").is_some_and(|save| save.label == "Saved"));
    ada.key("escape");
    until("she is back", || ada.shows("Channel general"));
    ada.in_front();
    pause(1000);

    let window = ada.window("Earlybird");
    let (_, high) = ada.shape();
    // Where there is nothing: the edge of the list, and the page beside it.
    let (list, page) = (
        Found { left: 4., top: high * 0.7, ..Default::default() },
        Found { left: 300., top: high * 0.3, ..Default::default() },
    );
    let (before, mut lost) = (ada.drawn().len(), 0);
    for _ in 0..20 {
        let shot = ada.photo(window, "moving");
        let ([red, green, blue], page) = (shot.at(&list, 0., 0.), shot.at(&page, 0., 0.));
        assert!(page.iter().max().unwrap() - page.iter().min().unwrap() > 15, "the page has no colour: {page:?}");
        // The greys of the theme are nearly the same in all three.
        lost += usize::from(red.max(green).max(blue) - red.min(green).min(blue) < 12);
        pause(100);
    }
    let drawn = ada.drawn().split_off(before);
    let count = |name: &str| drawn.iter().filter(|part| *part == name).count();
    let (alone, others) = (count("left"), count("messages"));
    println!("the list was drawn {alone} times, and was grey in {lost} of 20 pictures");
    assert!(alone > 2, "nothing moved: {drawn:?}");
    assert!(others * 3 < alone, "all of the window is drawn again for one photo: {others} of {alone} times");
    assert_eq!(lost, 0, "the list loses the colour of its server");
}

#[test]
#[ignore = "opens two copies of the app on the desktop"]
fn a_gif_moves_for_everyone_who_sees_it() {
    let folder = TempDir::new().unwrap();
    let file = folder.path().join("blinking.gif");
    blinking(&file);
    let ada = Desk::open("gif", "ada", SIZE, &[("EARLYBIRD_TEST_PICTURE", file.display().to_string())]);
    let bo = Desk::open("gif", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.write("look at me");
    ada.key("enter");
    until("Bo has it", || bo.shows("Ada: look at me"));

    open_settings(&ada, "You");
    until("her card is there", || ada.part("photo-here").is_some());
    ada.press("change-photo");
    let banner = ada.part("banner-here").unwrap();
    ada.tell(&format!("click {} {}", banner.left + banner.width * 0.6, banner.top + 30.));
    until("both are chosen", || ada.part("remove-photo").is_some() && ada.part("remove-banner").is_some());
    ada.press("save-profile");
    until("it is saved", || ada.part("save-profile").is_some_and(|save| save.label == "Saved"));
    // Until the note about joining is off the list.
    pause(6500);

    // He points at nothing of hers.
    bo.tell("move 640 5");
    let member = bo.select("label:\"Member Ada\"").pop().unwrap();
    let beside = Found { left: member.left + 20., width: 1., ..member };
    let author = bo.select("label:\"Profile of Ada\"").pop().unwrap();
    let list = blinks(&bo, "list", &beside, 0., 0.5);
    let message = blinks(&bo, "message", &author, 0.5, 0.5);
    // Not only when a picture is taken. They rest while another window is in front, and Windows decides which one is.
    let (before, front) = (bo.drawn().len(), in_front(&bo));
    pause(2000);
    let drawn = bo.drawn().split_off(before);
    println!("drawn by itself: {} parts", drawn.len());
    if front && in_front(&bo) {
        assert!(drawn.iter().any(|part| part == "members") && drawn.iter().any(|part| part == "messages"));
        assert!(drawn.iter().all(|part| part == "members" || part == "messages"), "too much is drawn: {drawn:?}");
    }

    bo.click("Profile of Ada");
    until("her profile opens", || bo.part("profile").is_some());
    pause(500);
    let profile = Found { height: 120., ..bo.part("profile").unwrap() };
    let banner = blinks(&bo, "profile-banner", &profile, 0.7, 0.4);
    let photo = blinks(&bo, "profile-photo", &profile, 56. / 340., 1.);
    println!("list {list}, message {message}, banner {banner}, photo {photo}");
    assert!(list && message && banner && photo);

    // Whoever likes it calm has them rest until pointed at.
    bo.key("escape");
    open_settings(&bo, "Look");
    // In Simple it is below the themes.
    bo.tell("scroll 700 450 0 -2000");
    pause(300);
    bo.click("When pointed at");
    bo.key("escape");
    until("the list is back", || bo.shows("Member Ada"));
    bo.tell("move 640 5");
    pause(500);
    assert!(!blinks(&bo, "list-at-rest", &beside, 0., 0.5), "it moves though he chose otherwise");
    bo.tell("move label:\"Member Ada\"");
    assert!(blinks(&bo, "list-pointed-at", &beside, 0., 0.5), "it does not move when pointed at");
}

/// Those who had Earlybird before there were two looks are told why it changed, once, and can have the old one back.
#[test]
#[ignore = "opens a copy of the app on the desktop"]
fn those_who_had_it_before_are_told_once() {
    // As if nobody had chosen: whatever this test is run in is not a choice either.
    let nothing = [("EARLYBIRD_DESIGN", String::new())];
    let data = Rc::new(TempDir::new().unwrap());
    {
        let mut node = Node::open(data.path()).unwrap();
        node.set_display_name("Ada").unwrap();
        node.create_server("Friends").unwrap();
    }
    let ada = Desk::open_with(data, "told", "ada", SIZE, &nothing);
    until("it is said", || ada.shows("Use Simple"));
    assert!(ada.in_skies(), "the new look is the usual one");
    pause(700);
    ada.picture("told");
    ada.click("Use Simple");
    until("the old look is back", || !ada.in_skies());
    until("and the note has gone", || !ada.shows("Use Simple"));
    pause(300);
    ada.picture("simple-again");
    let ada = Desk::open_with(ada.close(), "told", "ada", SIZE, &nothing);
    until("it is open again", || ada.part("home").is_some());
    pause(700);
    assert!(!ada.in_skies() && !ada.shows("Use Simple"));

    // Whoever starts with it has nothing to be told.
    let bo = Desk::open("told", "bo", SIZE, &nothing);
    bo.go_by("Bo");
    let bo = Desk::open_with(bo.close(), "told", "bo", SIZE, &nothing);
    until("it is open again", || bo.part("home").is_some());
    pause(700);
    assert!(bo.in_skies() && !bo.shows("Use Simple"));
}
