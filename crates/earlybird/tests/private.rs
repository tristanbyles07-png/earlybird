//! Private messages beside a server, and who has read what, on screen. Run it with
//!
//! `cargo test -p earlybird --features driver --test private -- --ignored --nocapture --test-threads=1`

mod desk;

use desk::{Desk, Found, pause, until};

const SIZE: (u32, u32) = (1280, 800);

fn say(desk: &Desk, words: &str) {
    desk.write(words);
    desk.key("enter");
    pause(200);
}

fn right(found: &Found) -> f64 {
    found.left + found.width
}

/// Where the messages of the server end, and private ones begin.
fn edges(desk: &Desk) -> (f64, f64) {
    let aside = desk.part("aside").expect("private messages are out");
    let chat = desk.part("chat").expect("the server is still there");
    assert!(chat.visible && aside.visible);
    (right(&chat), aside.left)
}

/// Has private messages come, or go, and waits until all has moved.
fn toggle(desk: &Desk) {
    desk.key("ctrl-shift-p");
    pause(800);
}

/// How the line reads that says who has read something. None if there is none.
fn seen(desk: &Desk) -> Option<String> {
    desk.part("seen").map(|found| found.label)
}

#[test]
#[ignore = "opens windows on this desktop"]
fn private_messages_come_in_beside_a_server() {
    let mut ada = Desk::open("private", "ada", SIZE, &[]);
    let bo = Desk::open("private", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    assert!(ada.part("private").is_none(), "at home they are listed anyway");
    ada.meet(&bo);
    ada.click("Channel general");
    bo.click("Channel general");
    say(&ada, "Who brings the tent?");
    until("Bo reads it", || bo.shows("Ada: Who brings the tent?"));

    // Somebody on the server is written to without leaving it.
    bo.in_front();
    if bo.part("aside").is_none() && !bo.shows("Member Ada") {
        bo.press("toggle-members");
        until("the people are listed", || bo.shows("Member Ada"));
    }
    // That Bo has joined is said over the list, for a while.
    pause(6000);
    bo.right_click("Member Ada");
    bo.choose("Message");
    until("a conversation with Ada", || bo.shows("Private with Ada"));
    pause(700);
    say(&bo, "psst, the tent is a surprise");
    until("it is said there", || bo.shows("Bo: psst, the tent is a surprise"));
    assert!(bo.shows("Ada: Who brings the tent?"), "the server is still there");
    let (chat, aside) = edges(&bo);
    assert!(chat <= aside, "nothing lies over the conversation: {chat} {aside}");
    bo.picture("beside");

    // Ada sees how much is new, and looks without leaving either.
    ada.in_front();
    until("Ada is told", || ada.part("private").is_some_and(|button| button.label.contains(", 1 new")));
    let before = right(&ada.part("chat").unwrap());
    ada.picture("told");
    // The notice about it goes by itself.
    pause(6000);
    toggle(&ada);
    until("Bo is listed", || ada.shows("Private with Bo"));
    let (chat, aside) = edges(&ada);
    assert!(chat < before - 200. && chat <= aside, "it makes way: {before} {chat} {aside}");
    ada.picture("listed");
    ada.click("Private with Bo");
    until("Ada reads it", || ada.shows("Bo: psst, the tent is a surprise"));
    pause(300);
    say(&ada, "my lips are sealed");
    until("Bo gets it", || bo.shows("Ada: my lips are sealed"));
    until("Bo hears that it was read", || seen(&bo).is_none_or(|words| words.starts_with("Seen today at ")));
    // What is half written on the server stays there.
    ada.key("f6");
    ada.key("f6");
    ada.click("Channel general");
    pause(300);
    ada.write("a dra");
    assert!(!ada.shows("Ada: a dra"));
    ada.click("Add a channel");
    pause(400);
    ada.write("food");
    ada.key("enter");
    until("another channel is open", || ada.shows("Channel food"));
    ada.click("Channel food");
    pause(500);
    assert!(ada.shows("Bo: psst, the tent is a surprise"), "it stays while one goes elsewhere");
    ada.picture("elsewhere");

    // The settings have it beside them as well.
    ada.key("ctrl-,");
    pause(600);
    assert!(ada.shows("Bo: psst, the tent is a surprise"));
    ada.picture("settings");
    ada.key("escape");
    pause(400);

    // As small as the window gets, there is still room for both.
    ada.resize((900, 560));
    pause(600);
    let (chat, aside) = edges(&ada);
    assert!(chat <= aside && ada.part("chat").unwrap().width >= 260., "{chat} {aside}");
    ada.picture("small");
    ada.resize(SIZE);
    pause(600);

    // Back to all of them, away, and there again after a restart.
    ada.press("aside-back");
    until("they are listed", || ada.shows("Private with Bo") && !ada.shows("Bo: psst, the tent is a surprise"));
    ada.click("Private with Bo");
    until("Ada is back there", || ada.shows("Bo: psst, the tent is a surprise"));

    // With all of them on screen, nothing lies over them. Without, a click on the notice opens it there.
    ada.press("aside-back");
    until("they are listed again", || ada.shows("Private with Bo"));
    pause(300);
    say(&bo, "one more thing");
    pause(2000);
    assert!(!ada.said("pop-up: Bo | one more thing"), "the list says so");
    ada.click("Private with Bo");
    until("Ada has read it", || ada.shows("Bo: one more thing"));
    ada.press("aside-back");
    ada.press("close-aside");
    pause(800);
    say(&bo, "and the last");
    until("Ada is told", || ada.said("pop-up: Bo | and the last"));
    pause(600);
    ada.click_at(1070., 118.);
    until("it opens at the side", || ada.shows("Bo: and the last") && ada.part("aside").is_some());
    assert!(ada.shows("Channel food"));
    pause(800);
    ada.press("close-aside");
    pause(800);
    assert!(ada.part("aside").is_none());
    assert!((right(&ada.part("chat").unwrap()) - before).abs() < 2., "all is where it was");
    toggle(&ada);
    until("it is open again", || ada.shows("Bo: psst, the tent is a surprise"));
    let kept = ada.close();
    let ada = Desk::open_with(kept, "private", "ada-again", SIZE, &[]);
    until("it is there after a restart", || ada.shows("Bo: psst, the tent is a surprise"));
    ada.picture("restarted");
    // It is said for a while that there is no backup yet.
    pause(6000);

    // In the whole window it is no longer beside itself.
    ada.press("aside-whole");
    until("it is open", || ada.shows("Conversation Bo") && ada.part("aside").is_none());
    pause(400);
    assert!(ada.part("private").is_none(), "they are listed there anyway");
    ada.picture("whole");
    ada.go_to("Friends");
    until("they are beside the server again", || ada.part("aside").is_some());
}

#[test]
#[ignore = "opens windows on this desktop"]
fn one_sees_who_has_read_a_message_and_when() {
    let ada = Desk::open("seen", "ada", SIZE, &[]);
    let bo = Desk::open("seen", "bo", SIZE, &[]);
    let cy = Desk::open("seen", "cy", SIZE, &[]);
    for (desk, name) in [(&ada, "Ada"), (&bo, "Bo"), (&cy, "Cy")] {
        desk.go_by(name);
    }
    ada.meet(&bo);
    let code = ada.invite();
    cy.add("add-join");
    cy.write(&code);
    cy.key("enter");
    until("Cy has joined", || cy.shows("Voice channel Lounge"));
    pause(500);
    for desk in [&ada, &bo, &cy] {
        desk.go_home();
        pause(500);
    }
    ada.go_to("Friends");
    pause(500);
    ada.click("Channel general");
    pause(300);
    say(&ada, "Dinner at eight?");
    until("Bo is told", || bo.shows("Server Friends"));
    pause(1200);
    assert_eq!(seen(&ada), None, "nobody has looked");

    bo.in_front();
    bo.go_to("Friends");
    until("Bo reads it", || bo.shows("Ada: Dinner at eight?"));
    until("Ada sees that", || seen(&ada).is_some_and(|words| words.starts_with("Seen by Bo, today at ")));
    assert_eq!(seen(&bo), None, "that is only for who wrote it");
    ada.picture("one");
    cy.in_front();
    cy.go_to("Friends");
    until("Ada sees both", || seen(&ada).as_deref() == Some("Seen by Bo and Cy"));
    ada.picture("both");
    ada.press("seen");
    until("Ada sees when", || ada.shows("Seen by"));
    pause(300);
    assert_eq!(ada.select("id:readers").len(), 1);
    ada.picture("when");
    ada.key("escape");
    pause(400);

    // Whoever turns it off neither tells nor hears.
    bo.key("ctrl-,");
    pause(500);
    bo.click("Privacy and network");
    until("it can be turned off", || bo.shows("Show who has read a message, and when"));
    bo.picture("setting");
    bo.click("Show who has read a message, and when");
    pause(300);
    bo.key("escape");
    pause(400);
    say(&ada, "Or nine?");
    until("Bo has it", || bo.shows("Ada: Or nine?"));
    cy.in_front();
    until("Cy has it", || cy.shows("Ada: Or nine?"));
    until("only Cy says so", || {
        let lines: Vec<String> = ada.select("id:seen").into_iter().map(|found| found.label).collect();
        lines.iter().any(|words| words.starts_with("Seen by Cy, ")) && !lines.iter().any(|words| words.contains("and"))
    });
    ada.right_click_message("Ada: Or nine?");
    assert!(ada.offers("Seen by"));
    ada.choose("Seen by");
    pause(400);
    ada.picture("not-everybody");
}
