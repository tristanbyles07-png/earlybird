//! Goes through the whole app and takes a picture of every place in it, to be looked at. What is said is made up. It goes
//! through Skies, or through the other look with `EARLYBIRD_DESIGN` set to `simple`.
//!
//! `cargo test -p earlybird --features driver --test skies -- --ignored --nocapture`

mod desk;

use std::time::{Duration, Instant};

use desk::{Desk, Shot, pause, until};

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
    let mut ada = Desk::open("skies", "ada", SIZE, &[]);
    let bo = Desk::open("skies", "bo", SIZE, &[]);
    let cleo = Desk::open("skies", "cleo", SIZE, &[]);
    pause(400);
    ada.picture("first");
    ada.click("Your name");
    ada.write("Ada");
    pause(300);
    ada.picture("first-named");
    ada.key("enter");
    until("Ada is home", || ada.shows("Create a server"));
    let in_skies = ada.in_skies();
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
    assert!(!ada.shows("Server settings"), "Esc closes the menu");
    ada.go_home();
    pause(300);
    for server in ["Climbing", "Family"] {
        ada.add("add-create");
        ada.write(server);
        ada.key("enter");
        until("there is a server", || ada.shows("Voice channel Lounge"));
        pause(400);
        ada.go_home();
        until("home again", || !ada.shows("Voice channel Lounge"));
    }
    pause(6500);
    ada.picture("home");
    if in_skies {
        ada.click("Join Lounge");
    } else {
        ada.go_to("Friends");
        ada.click("Voice channel Lounge");
        ada.go_home();
    }
    until("in the call from home", || ada.shows("Voice connected: Lounge · Friends"));
    pause(700);
    ada.picture("home-in-call");
    ada.go_to("Friends");
    pause(500);
    ada.picture("call");
    if in_skies {
        // One click on the crow has the servers slide out, another has them go back.
        ada.press("home");
        until("the servers are out", || ada.shows("Server Climbing") && ada.shows("Server Friends, open"));
        pause(800);
        ada.picture("servers");
        ada.press("home");
        until("they are gone", || !ada.shows("Server Climbing") && ada.shows("Server menu"));
        ada.press("home");
        until("they are out again", || ada.shows("Server Family"));
        ada.key("escape");
        until("Esc puts them away", || !ada.shows("Server Family"));
        ada.click("Voice channel Lounge");
        until("the page of the call is open", || ada.part("lounge").is_some() && ada.part("chat").is_none());
        pause(700);
        ada.picture("lounge");
        ada.click("Show the chat beside it");
        until("the chat is beside it", || ada.part("chat").is_some());
        pause(400);
        ada.picture("lounge-chat");
        ada.click("Hide the chat");
        until("it has gone", || ada.part("chat").is_none());
        ada.click(if ada.shows("Day") { "Day" } else { "Night" });
        pause(500);
        ada.picture("lounge-other-light");
        ada.click(if ada.shows("Day") { "Day" } else { "Night" });
        ada.resize((900, 560));
        pause(600);
        ada.picture("lounge-small");
        ada.resize(SIZE);
        ada.click("Channel general");
        until("the chat is open", || ada.part("chat").is_some() && ada.part("lounge").is_none());
        pause(300);
        ada.click(if ada.shows("Day") { "Day" } else { "Night" });
        pause(500);
        ada.picture("call-other-light");
        ada.go_home();
        pause(400);
        ada.picture("home-other-light");
        ada.go_to("Friends");
    }
    ada.resize((900, 560));
    pause(600);
    ada.picture("small");
    ada.press("toggle-members");
    pause(300);
    ada.picture("small-members");
    ada.press("toggle-members");
    ada.go_home();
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

/// Gives the server each of the views that came later, and the first ones back. Bo has every one of them behind the chat.
fn bo_sees_new_views(ada: &Desk, bo: &Desk) {
    ada.tell("move id:page");
    ada.tell("scroll 760 450 0 -2000");
    pause(300);
    ada.picture("new-views");
    // The ground, between the list and the chat.
    let ground = |shot: &Shot| shot.at(&shot.whole(), 276. / 1280., 780. / 800.);
    let mut seen = vec![ground(&bo.picture("first-view"))];
    for view in [
        "Palms by the lagoon",
        "Blossoms in spring",
        "Desert before evening",
        "Cabins in the snow",
        "Balloons in autumn",
        "Earth from the moon",
    ] {
        ada.click(view);
        until("it is chosen", || ada.shows(&format!("{view}, chosen")));
        let start = Instant::now();
        let new = loop {
            pause(300);
            let now = ground(&bo.picture(&view.replace(' ', "-")));
            if !seen.contains(&now) {
                break now;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "Bo does not see {view}");
        };
        seen.push(new);
    }
    ada.tell("scroll 760 450 0 2000");
    pause(300);
    ada.click("Pines and northern lights");
    until("the first one is back", || ada.shows("Pines and northern lights, chosen"));
}

/// Chooses what lies behind the messages one sends, on the page that is open.
fn own_messages(ada: &Desk) {
    let behind = |name: &str| format!("Your messages: {name}");
    assert!(ada.shows(&behind("As the view behind them, chosen")));
    ada.tell("move id:page");
    ada.tell("scroll 760 450 0 -2000");
    pause(300);
    ada.click(&behind("Sea after rain"));
    until("two other colours", || ada.shows(&behind("Sea after rain, chosen")));
    ada.click(&behind("Gold"));
    until("one colour", || ada.shows(&behind("Gold, chosen")));
    pause(300);
    ada.picture("own-colour-by-day");
    ada.press("mix");
    until("one can mix a colour", || ada.shows("HSLA"));
    pause(300);
    ada.picture("own-colour-mixed");
    ada.key("escape");
    until("the picker closes", || !ada.shows("HSLA"));
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_look_at_the_settings() {
    let mut ada = Desk::open("skies-settings", "ada", SIZE, &[]);
    let mut bo = Desk::open("skies-settings", "bo", SIZE, &[]);
    ada.resize((900, 560));
    pause(300);
    ada.picture("first-small");
    ada.resize(SIZE);
    ada.go_by("Ada");
    bo.go_by("Bo");
    let in_skies = ada.in_skies();
    ada.add("add-create");
    ada.write("Night owls");
    if in_skies {
        ada.click("Pines and northern lights");
    }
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
    if !in_skies {
        // Its menu is with the channels, and those are not here now.
        ada.key("escape");
        until("the channels are back", || ada.shows("Server menu"));
    }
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
    let join = bo.part("enter").expect("there is no button to join");
    assert!(join.left + join.width < 900. && join.top + join.height < 560., "the button is cut off");
    bo.resize(SIZE);
    bo.press("enter");
    until("Bo has joined", || bo.shows("Channel general"));

    if in_skies {
        bo_sees_new_views(&ada, &bo);
    }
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
        "Privacy and network",
        "Updates",
        "Key binds",
        "Look",
    ] {
        page(&ada, "Settings", name);
    }
    ada.resize((900, 560));
    pause(300);
    ada.picture("look-page-small");
    ada.resize(SIZE);
    ada.click(if in_skies { "Light: Day" } else { "Light" });
    pause(400);
    ada.picture("look-by-day");
    if in_skies {
        own_messages(&ada);
    }
    page(&ada, "Settings", "You");
    // Over to the other design and back, with the page still open.
    let (own, other) = if in_skies { ("Skies", "Simple") } else { ("Simple", "Skies") };
    ada.click("Look");
    ada.click(other);
    until("the other one is in use", || ada.shows(&format!("{other}, in use")));
    pause(400);
    ada.picture("look-other");
    ada.click(own);
    until("it is back", || ada.shows(&format!("{own}, in use")));
    ada.click(if in_skies { "Light: Night" } else { "Dark" });
    pause(300);
    ada.key("escape");
    pause(300);
    ada.go_home();
    pause(300);
    ada.click("Friends");
    pause(500);
    ada.picture("friends");
    if in_skies {
        // Her own words are on the colour she chose, also when she comes back.
        let ada = Desk::open_with(ada.close(), "skies-settings", "ada-again", SIZE, &[]);
        until("she is back", || ada.shows("Server Night owls") || ada.shows("Night owls"));
        ada.go_to("Night owls");
        until("her words are there", || ada.shows("Ada: Who is awake?"));
        pause(400);
        ada.picture("own-colour");
    }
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
    // Joining opened the page of the call.
    for desk in [&ada, &bo] {
        desk.click("Channel general");
    }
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

/// Writing a message is what one does all day, so nothing but the conversation is drawn for it.
#[test]
#[ignore = "opens windows on this desktop"]
fn typing_draws_neither_the_view_nor_the_columns() {
    let ada = Desk::open("typing", "ada", SIZE, &[]);
    ada.go_by("Ada");
    ada.add("add-create");
    ada.write("Friends");
    ada.key("enter");
    until("there is a server", || ada.shows("Channel general"));
    // Until the note about joining has gone, and all that moves is still.
    pause(7000);
    // Somebody may be using this PC. A window that comes to the front, or no longer is, is drawn anew, and rightly so.
    let mut written = String::new();
    for attempt in 1.. {
        ada.write_by_hand("h");
        pause(500);
        let (before, turns) = (ada.drawn(), ada.turned());
        ada.write_by_hand("ello there, who is up for a film? ");
        pause(500);
        let drawn = ada.drawn().split_off(before.len());
        written += "hello there, who is up for a film? ";
        assert_eq!(ada.half_written(), written);
        if ada.turned() == turns {
            assert!(drawn.is_empty(), "typing drew: {drawn:?}");
            break;
        }
        assert!(attempt < 5, "other windows keep getting in the way");
    }
}
