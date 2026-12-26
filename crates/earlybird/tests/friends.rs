//! The friends page, used by two people in two real windows on this computer.
//!
//! `cargo test -p earlybird --features driver --test friends -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 800);

/// Turns to one of the lists. In Skies they are all on one page.
fn turn_to(desk: &Desk, list: &str) {
    if !desk.in_skies() {
        // They are no longer what home is about.
        if desk.part("tab-add").is_none() {
            desk.click("Friends");
            until("the page of friends opens", || desk.part("tab-add").is_some());
        }
        desk.click(list);
    } else if desk.part("ask").is_none() {
        desk.click("Friends");
        until("the page of friends opens", || desk.part("ask").is_some());
    }
}

#[test]
#[ignore = "opens windows on this desktop"]
fn two_people_become_friends() {
    let ada = Desk::open("friends", "ada", SIZE, &[]);
    let mut bo = Desk::open("friends", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.picture("start");

    bo.click("Add a friend");
    until("Bo has a friend code", || bo.part("friend-code").is_some());
    let code = bo.part("friend-code").unwrap().label;
    assert!(code.starts_with("Earlybird/@") && code.len() == 20, "{code}");
    bo.picture("code");

    ada.click("Add a friend");
    until("Ada can add someone", || ada.part("friend-code").is_some());
    // The keyboard is in the box already.
    ada.write("Earlybird/@KJEvSVbhk");
    ada.key("enter");
    until("a wrong code is refused", || {
        ada.part("asked").is_some_and(|said| said.label.contains("nobody has that friend code"))
    });
    ada.key("ctrl-a");
    ada.write(&code);
    ada.key("tab");
    ada.write("hi, it is me");
    ada.key("enter");
    until("Ada's request is sent", || ada.part("asked").is_some_and(|said| said.label.contains("Bo")));
    ada.picture("asked");
    turn_to(&ada, "Pending");
    until("Ada waits", || ada.shows("Cancel the request to Bo"));
    ada.picture("waiting");

    until("Bo is asked", || bo.shows("Accept Ada") || bo.part("tab-pending").is_some());
    bo.click("Friends");
    until("Bo can answer", || bo.shows("Accept Ada") && bo.shows("Ignore Ada"));
    pause(600);
    bo.picture("answer");
    bo.click("Ignore Ada");
    until("Bo can still change their mind", || !bo.shows("Ignore Ada") && bo.shows("Accept Ada"));
    bo.click("Accept Ada");
    until("nobody waits any more", || !bo.shows("Accept Ada"));
    turn_to(&bo, "Online");
    until("Bo has a friend", || bo.shows("Friend Ada"));
    turn_to(&ada, "Online");
    until("Ada has a friend", || ada.shows("Friend Bo"));
    pause(600);
    ada.picture("friends");

    // No server is needed to write.
    ada.click("Friend Bo");
    pause(400);
    ada.write("hello Bo");
    ada.key("enter");
    until("it reaches Bo", || bo.shows("Conversation Ada"));
    ada.picture("conversation");
    // A code in a message is a card. It opens the pop-up for it, and goes no further by itself.
    ada.write("join us: Earlybird/KJEvSVbhk");
    ada.key("enter");
    until("Ada has a card", || ada.shows("An invite to a server, Earlybird/KJEvSVbhk"));
    assert!(!ada.shows("Look at it"), "her own has no button");
    bo.click("Conversation Ada");
    until("Bo has a card", || bo.shows("Look at it"));
    pause(300);
    bo.picture("card");
    bo.click("Look at it");
    until("Bo can join", || bo.shows("Join"));
    pause(300);
    bo.picture("join");
    bo.key("escape");
    until("the pop-up goes", || !bo.shows("Join"));
    bo.write(&code.replace("Earlybird/@", "add my brother: Earlybird/@"));
    bo.key("enter");
    until("Ada has a button", || ada.shows("Add friend"));
    ada.click("Add friend");
    until("the code is filled in", || ada.part("friend-code").is_some());
    pause(300);
    ada.picture("filled");
    ada.click("Notes to self");
    pause(300);
    ada.write("buy flour");
    ada.key("enter");
    pause(300);
    assert!(!ada.shows("Conversation Notes to self"), "the notes should be listed once");

    // Small windows have room for everything.
    bo.resize((900, 560));
    bo.click("Friends");
    pause(300);
    turn_to(&bo, "Add friend");
    pause(400);
    bo.picture("small");
    let button = bo.part(if bo.in_skies() { "ask" } else { "tab-add" }).unwrap();
    assert!(button.left + button.width <= 900., "it does not fit");
    bo.resize(SIZE);

    ada.go_home();
    turn_to(&ada, "All");
    until("Ada finds Bo's profile", || ada.shows("Profile of Bo"));
    ada.click("Profile of Bo");
    until("they can be removed", || ada.shows("Remove friend"));
    ada.picture("profile");
    ada.click("Remove friend");
    until("Ada is asked first", || ada.shows("Remove"));
    ada.key("enter");
    until("Ada has no friends", || !ada.shows("Friend Bo"));
    turn_to(&bo, "All");
    until("nor has Bo", || !bo.shows("Friend Ada"));

    // People on the same server need no code.
    ada.meet(&bo);
    ada.go_home();
    turn_to(&ada, "Add friend");
    until("Ada is offered Bo", || ada.shows("Add Bo"));
    pause(300);
    ada.picture("known");
    ada.click("Add Bo");
    until("Ada has asked", || !ada.shows("Add Bo"));
    bo.go_home();
    bo.click("Friends");
    until("Bo is asked again", || bo.shows("Accept Ada"));
    bo.click("Accept Ada");
    turn_to(&ada, "Online");
    until("friends once more", || ada.shows("Friend Bo"));
}
