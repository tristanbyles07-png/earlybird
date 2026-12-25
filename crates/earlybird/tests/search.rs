//! Finding what was said, and what is pinned. Run it with
//!
//! `cargo test -p earlybird --features driver --test search -- --ignored --nocapture --test-threads=1`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1200, 780);

fn say(desk: &Desk, words: &str) {
    desk.write(words);
    desk.key("enter");
    until("it is sent", || desk.shows(&format!("Ada: {words}")));
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_message_is_found_and_pinned() {
    let ada = Desk::open("search", "ada", SIZE, &[]);
    ada.go_by("Ada");
    ada.add("add-create");
    pause(400);
    ada.write("Friends");
    ada.key("enter");
    until("the server opens", || ada.shows("Channel general"));
    pause(500);
    ada.click("Channel general");
    say(&ada, "Dinner is on Friday");
    for n in 1..=24 {
        say(&ada, &format!("something else {n}"));
    }
    assert!(!ada.shows("Ada: Dinner is on Friday"), "it is out of sight by now");

    ada.key("ctrl-f");
    until("it can be searched", || ada.shows("Search messages"));
    pause(500);
    ada.write("friday");
    until("it is found", || ada.shows("Message by Ada: Dinner is on Friday"));
    pause(200);
    ada.picture("found");
    ada.key("enter");
    until("it is on screen", || ada.shows("Ada: Dinner is on Friday"));
    pause(500);
    ada.picture("there");

    assert!(ada.part("pins").is_none(), "nothing is pinned yet");
    ada.click("Ada: Dinner is on Friday");
    until("there are its buttons", || ada.part("pin").is_some());
    ada.press("pin");
    until("it is pinned", || ada.part("pins").is_some());
    pause(300);
    ada.picture("pinned");
    ada.click("Jump to the newest");
    until("it is out of sight", || !ada.shows("Ada: Dinner is on Friday"));
    ada.press("pins");
    until("it is in the list", || ada.shows("Message by Ada: Dinner is on Friday"));
    pause(400);
    ada.picture("pins");
    ada.click("Message by Ada: Dinner is on Friday");
    until("it is on screen again", || ada.shows("Ada: Dinner is on Friday"));
}
