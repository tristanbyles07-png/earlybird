//! What a right click offers, marking things as read, and deleting a server. Used by people in real windows on this
//! computer.
//!
//! `cargo test -p earlybird --features driver --test menus -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 860);

/// Clicks something with the right button, near its top left: what is in the middle may have a menu of its own.
fn right_click(desk: &Desk, label: &str) {
    let there = desk.called(label).unwrap_or_else(|| panic!("there is no {label}"));
    let (x, y) = (there.left + there.width.min(80.) / 2., there.top + (there.height / 2.).min(24.));
    desk.tell(&format!("click {x} {y} right"));
    until("there is a menu", || desk.part("popup-menu").is_some());
    pause(250);
}

fn offers(desk: &Desk, item: &str) -> bool {
    !desk.select(&format!("label:\"{item}\" within=popup-menu")).is_empty()
}

fn choose(desk: &Desk, item: &str) {
    desk.tell(&format!("click label:\"{item}\" within=popup-menu"));
    pause(300);
}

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
    right_click(&bo, "Server Friends");
    assert!(offers(&bo, "Leave server") && !offers(&bo, "Delete server"));
    bo.key("escape");

    // Its only owner may not leave, but may delete it.
    ada.go_home();
    until("Ada is home", || ada.shows("Server Friends"));
    pause(600);
    right_click(&ada, "Server Friends");
    assert!(offers(&ada, "Delete server") && !offers(&ada, "Leave server"));
    ada.picture("server");
    choose(&ada, "Delete server");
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

    right_click(&ada, "Bo: hello there");
    assert!(offers(&ada, "Reply") && offers(&ada, "Copy text") && offers(&ada, "Delete") && !offers(&ada, "Edit"));
    ada.picture("message");
    choose(&ada, "Pin for everyone");
    right_click(&ada, "Bo: hello there");
    until("it is pinned", || offers(&ada, "Unpin"));
    choose(&ada, "Reply");
    say(&ada, "and hello to you");
    until("Bo has the answer", || bo.shows("Ada: and hello to you"));
    right_click(&bo, "Ada: and hello to you");
    assert!(!offers(&bo, "Delete") && !offers(&bo, "Pin for everyone"), "Bo looks after nothing");
    bo.key("escape");
    right_click(&bo, "Bo: hello there");
    assert!(offers(&bo, "Edit") && offers(&bo, "Delete"));
    choose(&bo, "Edit");
    until("it can be changed", || bo.half_written() == "hello there");
    bo.key("escape");

    right_click(&bo, "Channel general");
    assert!(offers(&bo, "Open in its own window") && !offers(&bo, "Rename"));
    bo.key("escape");
    right_click(&ada, "Channel general");
    ada.picture("channel");
    choose(&ada, "Rename");
    pause(300);
    ada.write("Lobby");
    ada.key("enter");
    until("everyone sees the new name", || bo.shows("Channel lobby") && ada.shows("Channel lobby"));

    right_click(&ada, "Voice channel Lounge");
    assert!(offers(&ada, "Rename") && offers(&ada, "Remove"));
    ada.picture("voice");
    ada.key("escape");

    right_click(&ada, "Member Bo");
    ada.picture("person");
    choose(&ada, "Write to them");
    until("a conversation with Bo", || ada.shows("Conversation Bo"));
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
    right_click(&ada, "Server Friends");
    ada.picture("read");
    choose(&ada, "Mark as read");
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
    until("the keys are listed", || ada.shows("Settings: Keyboard shortcuts"));
    pause(400);
    ada.picture("keys");
}
