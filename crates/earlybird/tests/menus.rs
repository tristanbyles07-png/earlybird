//! What a right click offers, marking things as read, and deleting a server. Used by people in real windows on this
//! computer.
//!
//! `cargo test -p earlybird --features driver --test menus -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 860);

fn say(desk: &Desk, words: &str) {
    desk.write(words);
    desk.key("enter");
    pause(150);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_server_is_deleted_once_its_name_is_typed() {
    let ada = Desk::open("deleting", "ada", SIZE, &[]);
    let bo = Desk::open("deleting", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    say(&ada, "one last thing");
    until("Bo reads it", || bo.shows("Ada: one last thing"));

    // Bo may only leave.
    bo.go_home();
    until("Bo is home", || bo.shows("Server Friends"));
    pause(600);
    bo.right_click("Server Friends");
    assert!(bo.offers("Leave server") && !bo.offers("Delete server"));
    bo.key("escape");

    // Its only owner may not leave, but may delete it.
    ada.go_home();
    until("Ada is home", || ada.shows("Server Friends"));
    pause(600);
    ada.right_click("Server Friends");
    assert!(ada.offers("Delete server") && !ada.offers("Leave server"));
    ada.picture("server");
    ada.choose("Delete server");
    until("she is asked", || ada.part("delete-server").is_some());
    pause(400);
    ada.picture("asked");
    // Enter does nothing before the name is there, and neither does the button.
    ada.write("Friend");
    ada.key("enter");
    pause(500);
    assert!(ada.part("delete-server").is_some() && bo.shows("Server Friends"));
    ada.write("s");
    pause(200);
    ada.picture("typed");
    ada.press("delete-server");
    until("it is gone", || !ada.shows("Server Friends") && ada.part("delete-server").is_none());
    until("Bo is told", || bo.said("told: Friends was deleted by Ada"));
    until("it is gone for Bo", || !bo.shows("Server Friends"));
    pause(400);
    bo.picture("told");
    assert!(!ada.said("told:"), "she knows");
    assert!(!bo.said("no longer a member"));

    // It stays gone.
    let bo = Desk::open_as_it_was(bo.close(), "deleting", "bo-again");
    until("Bo is back", || bo.shows("Create a server") || bo.shows("Create or join"));
    pause(500);
    assert!(!bo.shows("Server Friends"));
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_server_is_deleted_from_its_settings() {
    let ada = Desk::open("deleting-there", "ada", SIZE, &[]);
    ada.go_by("Ada");
    ada.add("add-create");
    ada.write("Old place");
    ada.key("enter");
    until("there is a server", || ada.shows("Voice channel Lounge"));
    pause(500);
    ada.click("Server menu");
    until("the menu is open", || ada.shows("Delete server"));
    pause(400);
    ada.picture("menu");
    ada.click("Server settings");
    until("the settings are open", || ada.shows("Delete"));
    ada.click("Delete");
    until("the page is open", || ada.shows("Server settings: Delete"));
    pause(300);
    ada.picture("page");
    ada.press("ask-delete");
    until("she is asked", || ada.part("delete-server").is_some());
    pause(300);
    // Capitals and spaces do not matter.
    ada.write(" old  PLACE");
    ada.key("enter");
    until("it is gone", || !ada.shows("Server settings: Delete") && !ada.shows("Voice channel Lounge"));
    pause(400);
    ada.picture("gone");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_right_click_shows_what_can_be_done() {
    let ada = Desk::open("menus", "ada", SIZE, &[]);
    let bo = Desk::open("menus", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    say(&bo, "hello there");
    until("Ada reads it", || ada.shows("Bo: hello there"));
    pause(400);

    ada.right_click_message("Bo: hello there");
    assert!(
        ada.offers("Reply") && ada.offers("Copy text") && ada.offers("Delete message") && !ada.offers("Edit message")
    );
    ada.picture("message");
    ada.choose("Pin message");
    ada.right_click_message("Bo: hello there");
    until("it is pinned", || ada.offers("Unpin message"));
    ada.choose("Reply");
    say(&ada, "and hello to you");
    until("Bo has the answer", || bo.shows("Ada: and hello to you"));
    bo.right_click_message("Ada: and hello to you");
    assert!(!bo.offers("Delete message") && !bo.offers("Pin message"), "Bo looks after nothing");
    bo.key("escape");
    bo.right_click_message("Bo: hello there");
    assert!(bo.offers("Edit message") && bo.offers("Delete message"));
    bo.choose("Edit message");
    until("it can be changed", || bo.half_written() == "hello there");
    bo.key("escape");

    bo.right_click("Channel general");
    assert!(bo.offers("Open in its own window") && !bo.offers("Rename channel"));
    bo.key("escape");
    ada.right_click("Channel general");
    ada.picture("channel");
    ada.choose("Rename channel");
    pause(300);
    ada.write("Lobby");
    ada.key("enter");
    until("everyone sees the new name", || bo.shows("Channel lobby") && ada.shows("Channel lobby"));

    ada.right_click("Voice channel Lounge");
    assert!(ada.offers("Rename channel") && ada.offers("Remove channel"));
    ada.picture("voice");
    ada.key("escape");

    ada.right_click("Member Bo");
    ada.picture("person");
    ada.choose("Message");
    // Without leaving the server.
    until("a conversation with Bo", || ada.shows("Private with Bo"));
    assert!(ada.shows("Channel lobby"));
}

#[test]
#[ignore = "opens windows on this desktop"]
fn what_is_new_is_found_and_read_without_opening_it() {
    let ada = Desk::open("reading", "ada", SIZE, &[]);
    let bo = Desk::open("reading", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    let home = |desk: &Desk| {
        desk.go_home();
        until("home", || desk.shows("Server Friends") && !desk.shows("Channel general"));
        pause(600);
    };

    home(&ada);
    say(&bo, "is anyone here?");
    pause(1000);
    ada.key("ctrl-k");
    pause(500);
    ada.picture("find-new");
    ada.key("enter");
    until("the first is where something is new", || ada.shows("Bo: is anyone here?"));

    home(&ada);
    say(&bo, "hello?");
    pause(1000);
    ada.key("alt-shift-down");
    until("she is taken there", || ada.shows("Bo: hello?"));

    home(&ada);
    say(&bo, "well then");
    pause(1000);
    ada.right_click("Server Friends");
    ada.picture("read");
    ada.choose("Mark as read");
    pause(300);
    ada.key("alt-shift-down");
    pause(500);
    assert!(!ada.shows("Channel general"), "nothing is new any more");
    ada.picture("all-read");

    // Servers by their number, home, and the list of keys.
    ada.key("ctrl-1");
    until("the first server is open", || ada.shows("Channel general"));
    ada.key("alt-home");
    until("home again", || !ada.shows("Channel general"));
    ada.key("ctrl-/");
    until("the keys are listed", || ada.shows("Settings: Key binds"));
    pause(400);
    ada.picture("keys");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn every_other_place_has_a_menu_too() {
    let ada = Desk::open("around", "ada", SIZE, &[]);
    ada.go_by("Ada");
    ada.add("add-create");
    ada.write("Friends");
    ada.key("enter");
    until("there is a server", || ada.shows("Voice channel Lounge"));
    pause(500);

    // The room below the channels.
    ada.tell("click 150 560 right");
    until("it has a menu", || ada.part("popup-menu").is_some());
    pause(300);
    assert!(["Create channel", "Create voice channel", "Invite people"].iter().all(|item| ada.offers(item)));
    ada.picture("beside-the-channels");
    ada.choose("Create voice channel");
    pause(300);
    ada.write("Kitchen");
    ada.key("enter");
    until("there is another one", || ada.shows("Voice channel Kitchen"));

    // Ourselves, in the list and at the bottom.
    ada.right_click("Member Ada");
    assert!(["Profile", "Edit profile", "Set status", "Notes to self"].iter().all(|item| ada.offers(item)));
    assert!(!ada.offers("Message") && !ada.offers("Kick Ada"));
    ada.picture("ourselves");
    ada.key("escape");
    pause(200);
    ada.right_click("Mute (Ctrl+Shift+M)");
    assert!(ada.offers("Mute my microphone") && ada.offers("Microphone") && !ada.offers("Leave the call"));
    ada.picture("our-microphone");
    ada.choose("Mute my microphone");
    until("she is muted", || ada.shows("Unmute (Ctrl+Shift+M)"));

    // The server, and the way home.
    ada.go_home();
    until("home", || ada.shows("Server Friends") && !ada.shows("Channel general"));
    pause(600);
    ada.right_click("Server Friends");
    assert!(["Server settings", "Events", "Mute server", "Delete server"].iter().all(|item| ada.offers(item)));
    ada.picture("server");
    ada.point_at("Mute server");
    ada.choose("Until I turn it back on");
    ada.right_click("Server Friends");
    ada.choose("Unmute server");
    ada.right_click("Server Friends");
    assert!(ada.offers("Mute server"));
    ada.key("escape");
    pause(200);
    ada.tell(if ada.in_skies() { "click id:home right" } else { "click label:\"Home\" right" });
    until("Home has one", || ada.offers("Mark everything as read"));
}

/// Home, once Friends is among the servers there.
fn go_home(desk: &Desk) {
    desk.go_home();
    until("home", || desk.shows("Server Friends") && !desk.shows("Channel general"));
    pause(600);
}

/// Whether the key for the next place with something new goes anywhere from home.
fn finds_news(desk: &Desk) -> bool {
    desk.key("alt-shift-down");
    pause(600);
    desk.shows("Channel general")
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_channel_is_muted_and_a_message_is_unread_again() {
    let ada = Desk::open("muting", "ada", SIZE, &[]);
    let bo = Desk::open("muting", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);

    bo.right_click("Channel general");
    bo.point_at("Mute channel");
    bo.picture("for-how-long");
    bo.choose("For 1 hour");
    bo.right_click("Channel general");
    assert!(bo.offers("Unmute channel") && !bo.offers("Mute channel"));
    bo.point_at("Notification settings");
    bo.picture("worth-it");
    bo.choose("Only when I am tagged");
    go_home(&bo);
    say(&ada, "nobody hears this");
    pause(1000);
    bo.picture("muted-at-home");
    assert!(!finds_news(&bo), "it is muted");
    bo.right_click("Server Friends");
    assert!(bo.offers("Mute server"), "the server itself is not");
    bo.key("escape");
    say(&ada, "@Bo but this");
    pause(1000);
    assert!(finds_news(&bo), "tags still count");
    bo.right_click("Channel general");
    bo.choose("Unmute channel");
    go_home(&bo);
    say(&ada, "and this again");
    pause(1000);
    assert!(finds_news(&bo), "it is muted no longer");
    until("Bo reads it", || bo.shows("Ada: and this again"));

    // Unread stays unread for as long as one looks, and is read once one has come back.
    bo.in_front();
    pause(300);
    bo.right_click_message("Ada: and this again");
    bo.choose("Mark unread");
    until("a line says so", || bo.part("new-from-here").is_some());
    pause(500);
    bo.picture("unread");
    go_home(&bo);
    assert!(finds_news(&bo), "it is still there to be read");
    pause(500);
    go_home(&bo);
    assert!(!finds_news(&bo), "now it was read");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_right_click_has_the_sound_of_a_call() {
    let ada = Desk::open("sound", "ada", SIZE, &[]);
    let bo = Desk::open("sound", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);

    // Before there is a call.
    ada.right_click("Voice channel Lounge");
    assert!(["Join the call", "Invite people", "Mute channel", "Deafen"].iter().all(|item| ada.offers(item)));
    ada.point_at("Voice settings");
    ada.point_at("Microphone");
    until("Windows has said which there are", || ada.offers("Microphone 3 (made up for tests)"));
    ada.picture("microphones");
    ada.choose("Microphone 3 (made up for tests)");
    ada.right_click("Voice channel Lounge");
    ada.point_at("Voice settings");
    ada.point_at("Noise cancelling");
    ada.picture("noise");
    ada.choose("Standard");
    ada.right_click("Voice channel Lounge");
    ada.point_at("Voice settings");
    ada.choose("All voice settings");
    until("the settings have it too", || ada.shows("Microphone: Microphone 3 (made up for tests)"));
    ada.picture("in-the-settings");
    ada.key("escape");
    pause(300);

    for desk in [&ada, &bo] {
        until("the channel is there", || desk.shows("Voice channel Lounge"));
        desk.click("Voice channel Lounge");
    }
    // They start and stop speaking all the time.
    let seen = || ["Bo in voice", "Bo in voice, speaking"].iter().find_map(|label| ada.called(label));
    until("Bo is there", || seen().is_some());
    // Opened while Bo's bird still lands, it stays once that has.
    let bird = seen().unwrap();
    ada.tell(&format!("click {} {} right", bird.left + bird.width / 2., bird.top + bird.height / 2.));
    until("there is a menu", || ada.part("popup-menu").is_some());
    pause(2000);
    assert!(ada.offers("Mute for me"), "the menu has closed by itself");
    ada.key("escape");
    pause(300);
    let on_bo = || {
        let mut there = None;
        until("Bo is still there", || {
            there = seen();
            there.is_some()
        });
        let bo = there.unwrap();
        ada.tell(&format!("click {} {} right", bo.left + bo.width / 2., bo.top + bo.height / 2.));
        until("there is a menu", || ada.part("popup-menu").is_some());
        pause(300);
    };
    on_bo();
    assert!(["Profile", "Message", "Mute for me", "Kick Bo"].iter().all(|item| ada.offers(item)));
    assert!(ada.offers("100%"), "Bo is as loud as they are");
    ada.picture("bo-in-a-call");
    ada.choose("Mute for me");
    on_bo();
    assert!(ada.offers("0%"), "Bo is not heard");
    ada.click_across("Volume of Bo's voice", 0.75);
    until("Bo is turned up", || ada.offers("150%"));
    ada.choose("Mute for me");
    on_bo();
    assert!(ada.offers("0%"));
    ada.choose("Mute for me");
    on_bo();
    assert!(ada.offers("150%"), "as loud as before");
    ada.key("escape");
}
