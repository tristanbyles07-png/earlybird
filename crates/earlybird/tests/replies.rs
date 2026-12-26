//! What was said last on a server is shown at home, and answered from there. It goes through Skies, or through the other
//! look with `EARLYBIRD_DESIGN` set to `simple`. Run it with
//!
//! `cargo test -p earlybird --features driver --test replies -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 800);

fn say(desk: &Desk, words: &str) {
    desk.write(words);
    desk.key("enter");
    pause(200);
}

#[test]
#[ignore = "opens two copies of the app on the desktop"]
fn a_server_is_answered_from_home() {
    // In Simple, home is what is new, and has a test of its own: see `simple.rs`.
    let skies = [("EARLYBIRD_DESIGN", "skies".to_owned())];
    let mut ada = Desk::open("replies", "ada", SIZE, &skies);
    let bo = Desk::open("replies", "bo", SIZE, &skies);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.click("Add a channel");
    pause(400);
    ada.write("recipes");
    ada.key("enter");
    until("Bo has the channel", || bo.shows("Channel recipes"));
    ada.go_home();
    bo.click("Channel general");
    say(&bo, "who brings popcorn");
    until("it is at home", || ada.shows("Last on Friends: Bo in general: who brings popcorn"));
    ada.picture("said");

    // What is said elsewhere meanwhile does not take the answer with it.
    ada.click("Write on Friends");
    ada.write("I will");
    pause(300);
    bo.click("Channel recipes");
    say(&bo, "soup is on");
    pause(700);
    assert!(ada.shows("Last on Friends: Bo in general: who brings popcorn"), "another message took its place");
    ada.picture("writing");
    ada.key("enter");
    until("what is newest shows again", || ada.shows("Last on Friends: You in general: I will"));
    assert!(ada.shows("Write on Friends") && !ada.shows("Channel recipes"), "Ada has left home");
    bo.click("Channel general");
    until("Bo has the answer where they asked", || bo.shows("Ada: I will"));
    bo.picture("answered");
    say(&bo, "thanks");
    until("Bo's thanks are at home", || ada.shows("Last on Friends: Bo in general: thanks"));

    // While somebody is in voice, with the button this time, and at every size.
    bo.click("Voice channel Lounge");
    until("Bo is in the call", || bo.shows("Voice connected: Lounge · Friends"));
    bo.click("Channel general");
    pause(700);
    ada.picture("in-voice");
    assert!(ada.shows("Last on Friends: Bo in general: thanks"));
    ada.click("Write on Friends");
    ada.write("see you there");
    ada.click("Send to Friends");
    until("Bo has that too", || bo.shows("Ada: see you there"));
    ada.resize((900, 560));
    pause(600);
    ada.picture("small");
    ada.resize(SIZE);
    pause(400);

    // Of many servers, each has little room in Skies. What was said stays, and so does the box once one writes in it.
    for server in ["Climbing", "Cooking", "Family", "Films"] {
        ada.add("add-create");
        ada.write(server);
        ada.key("enter");
        until("there is another server", || ada.shows("Voice channel Lounge"));
        pause(300);
        ada.go_home();
    }
    let said = "Last on Friends: You in general: see you there";
    until("all are at home", || ada.shows(said) && ada.shows("Server Films"));
    pause(400);
    ada.picture("many");
    assert!(!ada.shows("Write on Friends"), "the box is where there is no room, or not where there is");
    bo.click("Leave voice");
    until("there is room for it", || ada.shows("Write on Friends"));
    ada.click("Write on Friends");
    ada.write("I bring lemon");
    bo.click("Voice channel Lounge");
    until("Bo is in the call again", || bo.shows("Voice connected: Lounge · Friends"));
    bo.click("Channel general");
    pause(700);
    ada.picture("many-writing");
    ada.write("ade");
    ada.key("enter");
    until("Bo has all of it", || bo.shows("Ada: I bring lemonade"));
    until("the room is for the call again", || !ada.shows("Write on Friends"));
    ada.click("Last on Friends: You in general: I bring lemonade");
    until("a click goes there", || ada.shows("Channel recipes") && ada.shows("Bo: who brings popcorn"));
    ada.picture("there");
}
