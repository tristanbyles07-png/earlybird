//! Takes the pictures shown in the README, from three copies of the app on this computer. What they say is made up. Run
//! it when the look has changed, look at the pictures, then copy them with `scripts/pictures.ps1`.
//!
//! `cargo test -p earlybird --features driver --test pictures -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 800);

/// Skies, by night: the same pictures whatever this computer is set to.
fn skies() -> Vec<(&'static str, String)> {
    vec![("EARLYBIRD_DESIGN", "skies".into())]
}

/// Has someone say something, and waits until everyone has it.
fn say(who: &Desk, name: &str, text: &str, everyone: &[&Desk]) {
    who.write(text);
    who.key("enter");
    for desk in everyone {
        until("it arrives", || desk.shows(&format!("{name}: {text}")));
    }
    pause(150);
}

/// Has someone react to a message.
fn react(who: &Desk, message: &str, emoji: &str) {
    who.click(message);
    until("there are tools", || who.shows(&format!("React with {emoji}")));
    who.click(&format!("React with {emoji}"));
    pause(200);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn pictures_for_the_readme() {
    // It takes no room, as nothing is in it.
    let files = tempfile::tempdir().unwrap();
    let film = files.path().join("Film night.mkv");
    std::fs::File::create(&film).unwrap();
    let made = std::process::Command::new("fsutil").args(["sparse", "setflag"]).arg(&film).output().unwrap();
    assert!(made.status.success());
    std::fs::OpenOptions::new().write(true).open(&film).unwrap().set_len(50_400_000_000).unwrap();
    let mut with_film = skies();
    with_film.push(("EARLYBIRD_TEST_SHARE", film.display().to_string()));
    let ada = Desk::open("pictures", "ada", SIZE, &with_film);
    let bo = Desk::open("pictures", "bo", SIZE, &skies());
    let cleo = Desk::open("pictures", "cleo", SIZE, &skies());
    let everyone = [&ada, &bo, &cleo];
    ada.go_by("Ada");
    bo.go_by("Bo");
    cleo.go_by("Cleo");
    for (server, view) in [("Climbing", "Peaks at noon"), ("Family", "Rooftops at dusk")] {
        ada.add("add-create");
        ada.write(server);
        ada.click(view);
        ada.key("enter");
        until("there is a server", || ada.shows("Voice channel Lounge"));
        pause(300);
    }
    ada.meet(&bo);
    let code = ada.invite();
    cleo.add("add-join");
    pause(300);
    cleo.write(&code);
    cleo.key("enter");
    until("everyone is here", || everyone.iter().all(|d| d.shows("Member Ada") && d.shows("Member Cleo")));

    for channel in ["film-club", "recipes"] {
        ada.click("Add a channel");
        pause(400);
        ada.write(channel);
        ada.key("enter");
        until("there is another channel", || ada.shows(&format!("Channel {channel}")));
        pause(400);
    }
    ada.click("Server menu");
    until("there is a menu", || ada.shows("Server settings"));
    pause(300);
    ada.click("Server settings");
    until("there are settings", || ada.shows("Roles"));
    ada.click("Roles");
    until("there are roles", || ada.part("new-role").is_some());
    ada.press("new-role");
    pause(400);
    ada.write("Film crew");
    ada.click("Colour #B86BFF");
    ada.click("Fades into #1ABC9C");
    ada.click("Look after channels");
    pause(6000);
    ada.picture("role");
    ada.press("save-role");
    until("the role is there", || ada.shows("Role Film crew"));
    ada.key("escape");
    pause(300);
    ada.click("Member Bo");
    until("Bo's profile is open", || ada.part("roles").is_some());
    pause(300);
    ada.press("roles");
    until("the role can be given", || ada.shows("Film crew"));
    ada.click("Film crew");
    pause(300);
    ada.key("escape");
    until("Bo stands under it", || ada.shows("FILM CREW — 1"));
    for desk in everyone {
        until("everyone has it", || desk.shows("Channel general"));
        desk.click("Channel general");
    }
    pause(400);
    say(&ada, "Ada", "Morning! Who is up for a film on Friday?", &everyone);
    say(&bo, "Bo", "Me. I vote for something with subtitles", &everyone);
    say(&cleo, "Cleo", "In, as long as it is not three hours again", &everyone);
    say(&ada, "Ada", "Ninety minutes, promise. I will share my screen in Lounge at eight", &everyone);
    say(&cleo, "Cleo", "Perfect. I am bringing popcorn 🍿", &everyone);
    ada.tell("move id:chat");
    ada.key("f9");
    pause(500);
    ada.picture("files");
    ada.key("f10");
    until("Ada is asked", || ada.part("share").is_some());
    pause(300);
    ada.key("enter");
    until("Ada shares it", || !ada.select("role:article").is_empty());
    react(&bo, "Ada: Morning! Who is up for a film on Friday?", "👍");
    react(&cleo, "Ada: Morning! Who is up for a film on Friday?", "👍");
    react(&ada, "Cleo: Perfect. I am bringing popcorn 🍿", "🎉");
    // Until what was said on the way here has faded. The pointer is out of the way.
    ada.tell("move 400 20");
    pause(6000);
    ada.picture("chat");

    let calling = "Voice connected: Lounge · Friends";
    for desk in [&bo, &cleo] {
        desk.click("Voice channel Lounge");
        until("in the call", || desk.shows(calling));
    }
    ada.click("Server menu");
    pause(700);
    ada.picture("menu");
    ada.key("escape");
    pause(300);
    ada.click("Home");
    pause(1000);
    ada.picture("home");
    ada.click("Join Lounge");
    until("in the call", || ada.shows(calling));
    ada.go_to("Friends");
    ada.press("share");
    until("there is a preview", || ada.part("preview").is_some());
    pause(900);
    ada.picture("go-live");
    ada.click("Go live");
    bo.click("Watch Ada's screen");
    cleo.click("Watch Ada's screen");
    until("both watch", || ada.shows("Sharing Test pattern, 2 watching"));
    ada.tell("move 400 20");
    pause(2500);
    ada.picture("call");

    // The other design, with the same server open.
    ada.key("ctrl-,");
    until("the settings are open", || ada.shows("Look"));
    ada.click("Look");
    ada.click("Simple");
    until("it looks simple", || ada.shows("Simple, in use"));
    ada.key("escape");
    pause(6000);
    ada.picture("simple");
}
