//! Goes through Skies and takes a picture of every place in it, to be looked at. What is said is made up.
//!
//! `cargo test -p earlybird --features driver --test skies -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 800);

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
    pause(120);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_look_at_everything() {
    let mut ada = Desk::open("skies", "ada", SIZE, &skies());
    let bo = Desk::open("skies", "bo", SIZE, &skies());
    let cleo = Desk::open("skies", "cleo", SIZE, &skies());
    pause(400);
    ada.picture("first");
    ada.click("Your name");
    ada.write("Ada");
    pause(300);
    ada.picture("first-named");
    ada.key("enter");
    until("Ada is home", || ada.shows("Create a server"));
    bo.go_by("Bo");
    cleo.go_by("Cleo");
    pause(400);
    ada.picture("no-server");
    ada.meet(&bo);
    let code = ada.invite();
    cleo.add("add-join");
    cleo.write(&code);
    cleo.key("enter");
    let everyone = [&ada, &bo, &cleo];
    until("everyone is here", || everyone.iter().all(|d| d.shows("Member Ada") && d.shows("Member Cleo")));
    for channel in ["film-club", "recipes"] {
        ada.click("Add a channel");
        pause(400);
        ada.write(channel);
        ada.key("enter");
        until("there is another channel", || ada.shows(&format!("Channel {channel}")));
        pause(300);
    }
    for desk in everyone {
        until("everyone has it", || desk.shows("Channel general"));
        desk.click("Channel general");
    }
    pause(300);
    say(&ada, "Ada", "Who is up for a film on Friday?", &everyone);
    say(&bo, "Bo", "Me. I vote for something with subtitles", &everyone);
    say(&bo, "Bo", "But not the one we saw last time", &everyone);
    say(&cleo, "Cleo", "In, as long as it is not three hours again", &everyone);
    say(&ada, "Ada", "Ninety minutes, promise. I will put it on in Lounge at eight", &everyone);
    say(&cleo, "Cleo", "Perfect. I am bringing popcorn", &everyone);
    cleo.click("Channel film-club");
    cleo.write("Subtitles are in the folder");
    cleo.key("enter");
    until("it is new for Ada", || ada.shows("Channel film-club"));
    pause(6500);
    ada.picture("server");
    ada.tell("move label:\"Bo: But not the one we saw last time\"");
    pause(300);
    ada.picture("pointed");
    ada.tell("move 400 20");

    for desk in [&bo, &cleo] {
        desk.click("Voice channel Lounge");
        until("in the call", || desk.shows("Voice connected: Lounge · Friends"));
    }
    pause(700);
    ada.picture("they-talk");
    ada.click("Server menu");
    pause(400);
    ada.picture("menu");
    ada.key("escape");
    pause(200);
    assert!(!ada.shows("Invite people"), "Esc closes the menu");
    ada.click("Home");
    pause(300);
    for server in ["Climbing", "Family"] {
        ada.add("add-create");
        ada.write(server);
        ada.key("enter");
        until("there is a server", || ada.shows("Voice channel Lounge"));
        pause(400);
        ada.click("Home");
        until("home again", || ada.part("add-create").is_some());
    }
    pause(6500);
    ada.picture("home");
    ada.click("Join Lounge");
    until("in the call from home", || ada.shows("Voice connected: Lounge · Friends"));
    pause(700);
    ada.picture("home-in-call");
    ada.go_to("Friends");
    pause(500);
    ada.picture("call");
    let other = if ada.shows("Day") { "Day" } else { "Night" };
    ada.click(other);
    pause(500);
    ada.picture("call-other-light");
    ada.click("Home");
    pause(400);
    ada.picture("home-other-light");
    ada.go_to("Friends");
    ada.resize((900, 560));
    pause(600);
    ada.picture("small");
    ada.press("toggle-members");
    pause(300);
    ada.picture("small-members");
    ada.press("toggle-members");
    ada.click("Home");
    pause(400);
    ada.picture("small-home");
    ada.resize((1920, 1080));
    pause(600);
    ada.picture("large-home");
    ada.go_to("Friends");
    pause(500);
    ada.picture("large");
}

/// Goes to a page of the settings that are open.
fn page(desk: &Desk, kind: &str, page: &str) {
    desk.click(page);
    until("the page is open", || desk.shows(&format!("{kind}: {page}")));
    pause(300);
    desk.picture(&page.to_lowercase().replace([' ', ','], "-"));
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_look_at_the_settings() {
    let mut ada = Desk::open("skies-settings", "ada", SIZE, &skies());
    let mut bo = Desk::open("skies-settings", "bo", SIZE, &skies());
    ada.resize((900, 560));
    pause(300);
    ada.picture("first-small");
    ada.resize(SIZE);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.add("add-create");
    ada.write("Night owls");
    ada.click("Pines and northern lights");
    pause(400);
    ada.picture("start");
    ada.resize((900, 560));
    pause(400);
    ada.picture("start-small");
    ada.resize(SIZE);
    ada.key("enter");
    until("there is a server", || ada.shows("Voice channel Lounge"));
    say(&ada, "Ada", "Who is awake?", &[&ada]);

    ada.click("Server menu");
    until("the menu is open", || ada.shows("Server settings"));
    pause(200);
    ada.click("Server settings");
    until("the settings are open", || ada.shows("Server settings: Name and view"));
    page(&ada, "Server settings", "About and rules");
    ada.click("Where we play on Fridays");
    ada.write("Games and films, late. Whoever is up is welcome.");
    ada.click("Be kind.");
    ada.write("No spoilers. Losing is allowed, sulking is not.");
    ada.press("save-about");
    page(&ada, "Server settings", "Name and view");
    let code = ada.invite();
    bo.add("add-join");
    bo.write(&code);
    pause(300);
    bo.picture("join");
    bo.press("look-first");
    until("Bo sees the server", || bo.shows("Looking at Night owls"));
    pause(500);
    bo.picture("look");
    bo.resize((900, 560));
    pause(400);
    bo.picture("look-small");
    bo.resize(SIZE);
    bo.press("enter");
    until("Bo has joined", || bo.shows("Channel general"));

    if !ada.shows("Server settings: Name and view") {
        ada.click("Server menu");
        until("the menu is open", || ada.shows("Server settings"));
        pause(200);
        ada.click("Server settings");
    }
    page(&ada, "Server settings", "Roles");
    for (name, colour) in
        [("Film crew", "Colour #B86BFF"), ("Cooks", "Colour #2ECC71"), ("Up all night", "Colour #7289FF")]
    {
        ada.press("new-role");
        pause(300);
        ada.write(name);
        ada.click(colour);
        ada.press("save-role");
        until("the role is there", || ada.shows(&format!("See as {name}")));
    }
    ada.click("Give Bo Up all night");
    pause(300);
    ada.picture("three-roles");
    ada.resize((900, 560));
    pause(300);
    ada.picture("roles-small");
    ada.resize(SIZE);
    page(&ada, "Server settings", "People");
    page(&ada, "Server settings", "Events");
    for name in ["Film night", "Quiz"] {
        ada.press("plan");
        pause(400);
        ada.write(name);
        ada.press("save-event");
        until("it is planned", || ada.shows(&format!("Event {name}")));
        pause(300);
    }
    ada.picture("two-events");
    for name in ["Channels", "Emoji, stickers and sounds", "Message filter", "Save a copy", "Leave"] {
        page(&ada, "Server settings", name);
    }
    ada.key("escape");
    pause(300);

    ada.key("ctrl-,");
    until("the settings are open", || ada.shows("Settings: You"));
    for name in [
        "You",
        "Voice and screen",
        "Sounds",
        "Identity and backup",
        "Shared files",
        "Network and data",
        "Updates",
        "Keyboard shortcuts",
        "Look",
    ] {
        page(&ada, "Settings", name);
    }
    ada.resize((900, 560));
    pause(300);
    ada.picture("look-page-small");
    ada.resize(SIZE);
    ada.click("Light: Day");
    pause(400);
    ada.picture("look-by-day");
    page(&ada, "Settings", "You");
    // Over to the other design and back, with the page still open.
    ada.click("Look");
    ada.click("Simple");
    until("the other one is in use", || ada.shows("Simple, in use"));
    pause(400);
    ada.picture("look-simple");
    ada.click("Skies");
    until("it is back", || ada.shows("Skies, in use"));
    ada.click("Light: Night");
    pause(300);
    ada.key("escape");
    pause(300);
    ada.click("Home");
    pause(300);
    ada.click("Friends");
    pause(500);
    ada.picture("friends");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn the_design_changes_in_the_middle_of_a_call() {
    const CALL: &str = "Voice connected: Lounge · Friends";
    let ada = Desk::open("change", "ada", SIZE, &skies());
    let bo = Desk::open("change", "bo", SIZE, &skies());
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    for desk in [&ada, &bo] {
        desk.click("Channel general");
        desk.click("Voice channel Lounge");
        until("in the call", || desk.shows(CALL));
    }
    ada.click("Channel general");
    let with_him = || ["Ada in voice", "Ada in voice, speaking"].iter().any(|label| bo.shows(label));
    until("Bo has her with him", with_him);
    say(&ada, "Ada", "one moment", &[&ada, &bo]);
    ada.write("half a thought");
    for (n, design) in ["Simple", "Skies", "Simple", "Skies"].into_iter().enumerate() {
        ada.key("ctrl-,");
        until("the settings are open", || ada.shows("Settings: You"));
        ada.click("Look");
        until("the page is open", || ada.shows("Settings: Look"));
        ada.click(design);
        until("it is in use", || ada.shows(&format!("{design}, in use")));
        assert!(with_him() || with_him(), "Ada has left the call");
        say(&bo, "Bo", &format!("message {n}"), &[&bo]);
        ada.key("escape");
        until("the channel is open again", || ada.shows("Ada: one moment"));
        until("with what was said meanwhile", || ada.shows(&format!("Bo: message {n}")));
        assert_eq!(ada.half_written(), "half a thought");
        assert!(ada.shows(CALL), "the call has ended");
        assert_eq!(ada.in_skies(), design == "Skies");
        pause(300);
        ada.picture(&design.to_lowercase());
    }
    ada.key("enter");
    until("Bo gets it", || bo.shows("Ada: half a thought"));
}
