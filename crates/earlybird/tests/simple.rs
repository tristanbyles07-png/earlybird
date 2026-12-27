//! The plain design as it comes: one line to write in and to go anywhere with, conversations side by side, and what is
//! new at home. Used by people in real windows on this computer.
//!
//! `cargo test -p earlybird --features driver --test simple -- --ignored --nocapture`

mod desk;

use desk::{Desk, Found, pause, until};

const SIZE: (u32, u32) = (1280, 800);

/// The plain design, with the list of places away: whichever design other tests are for.
fn plain() -> [(&'static str, String); 2] {
    [("EARLYBIRD_LIST", "comes".to_owned()), ("EARLYBIRD_DESIGN", "simple".to_owned())]
}

fn open(test: &str, name: &str) -> Desk {
    Desk::open(test, name, SIZE, &plain())
}

fn say(desk: &Desk, words: &str) {
    desk.write(words);
    desk.key("enter");
    pause(200);
}

/// Has the list of places come.
fn list(desk: &Desk) {
    desk.key("ctrl-b");
    until("the list is there", || desk.part("places-over").is_some());
    pause(300);
}

fn channel(desk: &Desk, name: &str) {
    list(desk);
    desk.click("Add a channel");
    pause(400);
    desk.write(name);
    desk.key("enter");
    until("the channel is open", || desk.shows(&format!("Write “{name}” to {name}")) || desk.part("chat").is_some());
    pause(500);
    if desk.part("places-over").is_some() {
        desk.click(&format!("Channel {name}"));
        pause(300);
    }
}

fn meet(ada: &Desk, bo: &Desk) {
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.add("add-create");
    ada.write("Friends");
    ada.key("enter");
    until("the server is open", || ada.shows("Join Lounge"));
    assert!(!ada.shows("Channel general"), "the list only comes when asked for");
    list(ada);
    let code = ada.invite();
    ada.key("escape");
    until("the list has gone", || ada.part("places-over").is_none());
    bo.add("add-join");
    bo.write(&code);
    bo.key("enter");
    until("Bo has joined", || bo.shows("Join Lounge"));
    pause(500);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn one_line_writes_and_goes_anywhere() {
    let (ada, bo) = (open("one-line", "ada"), open("one-line", "bo"));
    meet(&ada, &bo);
    channel(&ada, "film-club");
    say(&ada, "Friday, eight o'clock?");
    until("Bo has it", || bo.shows("film-club on Friends, 1 new"));
    say(&bo, "Has anybody seen my umbrella? The blue one.");
    until("Ada has it", || ada.shows("general on Friends, 1 new"));
    pause(400);
    ada.picture("one-line");

    // Writing a message draws nothing but the line. Unless the window turned to the front or back: then all of it is.
    pause(5000);
    for attempt in 1.. {
        ada.write_by_hand("w");
        pause(500);
        let (before, turns) = (ada.drawn(), ada.turned());
        ada.write_by_hand("ho else is up for it? ");
        pause(500);
        let drawn = ada.drawn().split_off(before.len());
        if ada.turned() == turns {
            assert!(drawn.is_empty(), "typing drew: {drawn:?}");
            break;
        }
        assert!(attempt < 5, "other windows keep getting in the way");
    }
    ada.key("enter");
    until("Bo has more", || bo.shows("film-club on Friends, 2 new"));

    // Bo goes there by its name.
    bo.write_by_hand("fi");
    until("Bo is shown the way", || bo.shows("Go to film-club, Friends"));
    pause(200);
    bo.picture("finds");
    bo.key("tab");
    until("Bo is there", || bo.shows("Ada: Friday, eight o'clock?"));
    assert_eq!(bo.half_written(), "", "it was not a message");
    assert!(!bo.shows("Bo: fi"));

    // What only looks like a name is sent as ever.
    bo.write_by_hand("ge");
    until("it could be a place", || bo.part("finds").is_some());
    bo.key("enter");
    until("Ada reads it", || ada.shows("Bo: ge"));
    // Escape has the list go until something else is written.
    bo.write_by_hand("ge");
    until("it could be a place", || bo.part("finds").is_some());
    bo.key("escape");
    until("it is gone", || bo.part("finds").is_none());
    bo.write_by_hand("n");
    pause(400);
    assert!(bo.part("finds").is_none() && bo.half_written() == "gen");
    for _ in 0..3 {
        bo.key("backspace");
    }
    // Down the list and Enter goes there too.
    bo.write_by_hand("gen");
    until("Bo is shown the way", || bo.shows("Go to general, Friends"));
    bo.key("down");
    bo.key("enter");
    until("Bo is back", || bo.shows("Bo: Has anybody seen my umbrella? The blue one."));

    // The list comes over the conversation, and goes once one has chosen.
    list(&ada);
    ada.picture("list");
    ada.click("Channel general");
    until("Ada is there", || ada.shows("Bo: Has anybody seen my umbrella? The blue one."));
    assert!(ada.part("places-over").is_none());

    // A call is in one line above the one to write in.
    ada.click("Join Lounge");
    until("Ada is in the call", || ada.shows("Voice connected: Lounge · Friends"));
    until("Bo sees it", || bo.shows("Join Lounge"));
    pause(1200);
    ada.picture("in-a-call");
    bo.picture("somebody-is-in");
    ada.click("Leave voice");
    until("Ada has left", || !ada.shows("Voice connected: Lounge · Friends"));

    // Whoever wants the list to stay has it stay.
    list(&bo);
    bo.click("Keep the list open");
    until("it stays", || bo.part("places-over").is_none() && bo.shows("Channel general"));
    pause(400);
    bo.picture("list-stays");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn conversations_are_side_by_side() {
    let (ada, bo) = (open("columns", "ada"), open("columns", "bo"));
    meet(&ada, &bo);
    channel(&ada, "film-club");
    say(&ada, "In film-club");
    until("Bo has it", || bo.shows("film-club on Friends, 1 new"));
    ada.key("ctrl-shift-b");
    until("there is a list", || ada.shows("general on Friends"));
    ada.write("gen");
    ada.key("enter");
    until("it is beside", || ada.part("columns").is_some() && ada.select("id:chat").len() == 2);
    pause(500);
    // The keyboard is in the new one.
    ada.write_by_hand("In general");
    ada.key("enter");
    until("Bo has it", || bo.shows("Ada: In general"));
    assert!(ada.shows("Ada: In film-club") && ada.shows("Ada: In general"));
    say(&bo, "I read you");
    until("Ada sees it at once", || ada.shows("Bo: I read you"));
    pause(700);
    assert!(!ada.shows("general on Friends, 1 new"), "it is on screen");

    ada.picture("two");
    // Either column has a way in.
    ada.tell("click label:\"Join Lounge\" nth=0");
    until("Ada is in the call", || ada.shows("Voice connected: Lounge · Friends"));
    bo.click("Join Lounge");
    pause(1800);
    ada.picture("columns");

    // They are there again after a restart. A call is not.
    let ada = Desk::open_with(ada.close(), "columns", "ada-again", SIZE, &plain());
    until("both are there", || ada.select("id:chat").len() == 2);
    pause(900);
    ada.picture("again");
    ada.click("Close film-club");
    until("one is left", || ada.part("columns").is_none());
    pause(300);
    assert_eq!(ada.select("id:chat").len(), 1);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn home_is_what_is_new() {
    let (ada, bo) = (open("news", "ada"), open("news", "bo"));
    meet(&ada, &bo);
    channel(&ada, "film-club");
    ada.go_home();
    until("there is nothing", || ada.shows("You have read everything"));
    ada.picture("nothing");
    for words in ["One", "Two", "Three", "Four"] {
        say(&bo, words);
    }
    bo.write_by_hand("fi");
    until("Bo is shown the way", || bo.shows("Go to film-club, Friends"));
    bo.key("tab");
    pause(600);
    say(&bo, "Shall we see the one about the lighthouse?");
    until("Ada has both", || {
        ada.shows("Go to general, Friends, the last 3 of 4") && ada.shows("Go to film-club, Friends")
    });
    assert!(ada.shows("Bo: Four") && !ada.shows("Bo: One"));
    pause(400);
    ada.picture("news");

    // Answering is reading. What was said stays while one is here.
    ada.click("Answer film-club");
    ada.write("Yes, please");
    ada.key("enter");
    until("Bo has the answer", || bo.shows("Ada: Yes, please"));
    until("it is there too", || ada.shows("Ada: Yes, please"));
    ada.click("Mark general as read");
    until("it is gone", || !ada.shows("Bo: Four"));
    // What one writes stays with the place, whatever else is said.
    ada.click("Answer film-club");
    ada.write("Eight o");
    say(&bo, "I will get tickets");
    until("Ada sees that too", || ada.shows("Bo: I will get tickets"));
    ada.write("'clock");
    ada.key("enter");
    until("Bo has all of it", || bo.shows("Ada: Eight o'clock"));
    pause(400);
    ada.picture("answered");

    bo.click("Join Lounge");
    until("there is a call", || ada.shows("Join Lounge"));
    pause(1000);
    ada.picture("call");
    ada.click("Bo: I will get tickets");
    until("Ada is there", || ada.part("chat").is_some());

    // Once all is read, what was said last on a server can still be answered from home.
    ada.go_home();
    until("nothing is new", || ada.shows("You have read everything") && ada.shows("Write on Friends"));
    ada.click("Write on Friends");
    ada.write("See you there");
    ada.click("Send to Friends");
    until("Bo has it", || bo.shows("Ada: See you there"));
}

/// What one reads and writes stays where it is, whatever happens elsewhere, and is as wide as it can be read. No server
/// has a colour that was not asked for.
#[test]
#[ignore = "opens windows on this desktop"]
fn nothing_jumps_and_nothing_is_coloured() {
    let ada = Desk::open("steady", "ada", (2560, 1392), &plain());
    let bo = open("steady", "bo");
    meet(&ada, &bo);
    channel(&ada, "film-club");
    say(&ada, "Has anybody seen my umbrella?");
    // Both ends of the line, and what was said above it.
    let place = || {
        ["Share a folder or files", "Send", "Ada: Has anybody seen my umbrella?"].map(|label| {
            let found = ada.called(label).unwrap_or_else(|| panic!("there is no {label}"));
            (found.left.round(), found.top.round())
        })
    };
    // The note about joining is over the page for a while.
    pause(6000);
    let before = place();
    let shot = ada.picture("quiet");
    let grey = |left: f64, top: f64| {
        let colour = shot.at(&Found { left, top, ..Default::default() }, 0., 0.);
        assert!(
            colour.iter().max().unwrap() - colour.iter().min().unwrap() < 12,
            "a colour nobody asked for: {colour:?}"
        );
    };
    grey(60., 700.);
    grey(1280., 500.);
    grey(1280., 4.);
    say(&bo, "It is at my place.");
    until("something is new elsewhere", || ada.shows("general on Friends, 1 new"));
    pause(300);
    let after = place();
    ada.picture("new-elsewhere");
    assert_eq!(before, after, "something jumped");
    let [(files, _), (send, _), _] = after;
    assert!(send - files < 980., "the line is too wide: {files} to {send}");
}

/// Everything at once: servers, a conversation in private, columns that do not fit, and little room.
#[test]
#[ignore = "opens windows on this desktop"]
fn it_fits_small_windows_and_light_themes() {
    let (mut ada, bo) = (open("small", "ada"), open("small", "bo"));
    meet(&ada, &bo);
    channel(&ada, "film-club");
    ada.write("Friday, eight o'clock? We could see the one about the lighthouse, and eat something before that.");
    ada.key("enter");
    list(&ada);
    ada.click("Create or join");
    until("she can choose", || ada.part("add-create").is_some());
    ada.press("add-create");
    ada.write("Allotment");
    ada.key("enter");
    until("the second server is open", || ada.part("places-over").is_none() && ada.shows("Join Lounge"));
    pause(400);
    say(&ada, "The beans are up");
    ada.picture("second");
    ada.resize((900, 560));
    pause(400);
    ada.picture("small");
    list(&ada);
    ada.picture("small-list");
    ada.key("escape");
    // One with her notes, and one of the other server.
    for name in ["Notes", "film"] {
        ada.key("ctrl-shift-b");
        pause(300);
        ada.write(name);
        pause(200);
        ada.key("enter");
        pause(500);
    }
    until("there are three", || ada.select("id:chat").len() == 3);
    ada.write_by_hand("A note");
    pause(200);
    ada.picture("small-columns");
    ada.resize((1700, 900));
    pause(500);
    ada.picture("wide-columns");
    // Shift+F6 goes to what was said, then to the column before, and F6 on to the next one.
    ada.key("shift-f6");
    ada.key("shift-f6");
    pause(300);
    ada.write_by_hand("flour");
    ada.key("enter");
    until("it is a note", || ada.shows("Ada: flour"));
    ada.key("f6");
    pause(300);
    ada.write_by_hand("!");
    ada.key("enter");
    until("what was begun is still there", || ada.shows("Ada: A note!"));
    ada.key("ctrl-,");
    pause(600);
    ada.click("Look");
    pause(400);
    ada.picture("look");
    ada.click("Light");
    pause(300);
    ada.key("escape");
    until("the columns are back", || ada.part("columns").is_some());
    pause(500);
    ada.picture("light-columns");
    ada.resize(SIZE);
    ada.click("Home");
    until("she is home", || ada.part("news-page").is_some());
    pause(400);
    ada.picture("light-home");
    list_server(&ada, "Allotment");
    pause(500);
    assert!(ada.part("places-over").is_none(), "one goes straight there from home");
    ada.picture("light-again");
}

fn list_server(desk: &Desk, server: &str) {
    desk.click(&format!("Server {server}"));
    until("it is open", || desk.part("chat").is_some());
}
