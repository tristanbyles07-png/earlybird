//! Naming someone with `@`: picking them from the list, how it looks on both sides, and how they are told. Run it with
//!
//! `cargo test -p earlybird --features driver --test tags -- --ignored --nocapture --test-threads=1`

mod desk;

use desk::{Desk, pause, until};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

const SIZE: (u32, u32) = (1200, 780);
/// Long enough for what must not happen to have happened.
const A_WHILE: u64 = 1500;

fn say(desk: &Desk, words: &str) {
    desk.write(words);
    desk.key("enter");
    pause(200);
}

/// Bo and Ada on a server, with Ada's window the one in use, and a channel besides the one Bo writes in.
fn two(test: &str) -> (Desk, Desk) {
    let bo = Desk::open(test, "bo", SIZE, &[]);
    bo.go_by("Bo");
    let ada = Desk::open(test, "ada", SIZE, &[]);
    ada.go_by("Ada");
    ada.meet(&bo);
    ada.key("escape");
    ada.click("Add a channel");
    pause(400);
    ada.write("other");
    ada.key("enter");
    until("there is another channel", || ada.shows("Channel other"));
    ada.click("Channel other");
    bo.key("escape");
    bo.click("Channel general");
    pause(300);
    (bo, ada)
}

fn pop_ups(desk: &Desk) -> usize {
    desk.said_times("pop-up: ")
}

#[test]
#[ignore = "opens windows on this desktop"]
fn someone_is_picked_and_told() {
    let (bo, ada) = two("tags");

    // An @ alone opens the list, and does not get in the way.
    bo.write("@");
    until("everyone is there to pick", || bo.shows("Tag everyone") && bo.shows("Tag Ada"));
    assert!(!bo.shows("Tag Bo"), "there is no need to tag oneself");
    pause(200);
    bo.picture("list");
    bo.key("enter");
    until("it is sent as it is", || bo.shows("Bo: @") && !bo.shows("Tag everyone"));
    pause(A_WHILE);
    assert_eq!(pop_ups(&ada), 0, "nobody was named");
    assert!(!ada.shows("You were tagged"));

    // A few letters and Enter.
    bo.write("hi @a");
    until("only Ada is left", || bo.shows("Tag Ada") && !bo.shows("Tag everyone"));
    bo.key("enter");
    until("she is picked, and nothing is sent yet", || bo.half_written() == "hi @Ada ");
    assert!(!bo.shows("Tag Ada"));
    say(&bo, "look");
    until("it is sent", || bo.shows("Bo: hi @Ada look"));
    until("Ada is told in her window", || ada.said("pop-up: Bo mentioned you in #general, Friends | hi @Ada look"));
    until("the channel is marked", || ada.shows("You were tagged"));
    pause(400);
    ada.picture("told");
    ada.click("Channel general");
    until("she reads it", || ada.shows("Bo: hi @Ada look") && !ada.shows("You were tagged"));
    pause(600);
    ada.picture("read");
    bo.picture("sent");
    ada.click("@Ada");
    until("a tag leads to a profile", || ada.part("profile").is_some());
    ada.key("escape");
    pause(300);

    // Esc closes the list, and only that. A whole name is sent at once.
    bo.write("@a");
    until("the list is back", || bo.shows("Tag Ada"));
    bo.key("escape");
    until("it closes", || !bo.shows("Tag Ada"));
    assert_eq!(bo.half_written(), "@a");
    say(&bo, "da");
    until("typed by hand, it is a tag too", || bo.shows("Bo: @Ada"));

    // Arrows and Tab.
    bo.write("@");
    until("the list is back", || bo.shows("Tag everyone"));
    bo.key("down");
    bo.key("down");
    bo.key("up");
    bo.key("down");
    bo.key("tab");
    until("the second one is picked", || bo.half_written() == "@Ada ");
    // Changing it keeps who is meant.
    say(&bo, "one");
    until("it is sent", || ada.shows("Bo: @Ada one"));
    bo.key("up");
    until("it is written as before", || bo.half_written() == "@Ada one");
    say(&bo, "!");
    until("it still names her", || ada.shows("Bo: @Ada one!"));
    assert_eq!(pop_ups(&ada), 1, "she was reading the channel all along");

    // In private there is no need for a tag.
    ada.click("Channel other");
    pause(300);
    bo.click("Member Ada");
    until("Ada's profile opens", || bo.part("message").is_some());
    pause(300);
    bo.press("message");
    until("Bo is where he can write to Ada", || bo.shows("Conversation Ada"));
    pause(300);
    say(&bo, "just between us");
    until("Ada is told of that", || ada.said("pop-up: Bo | just between us"));
    pause(400);
    ada.picture("private");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn someone_away_is_told_by_windows() {
    let (bo, ada) = two("tags-away");
    ada.key("ctrl-,");
    until("there are settings", || ada.shows("While you are away"));
    ada.click("While you are away");
    until("it can be chosen", || ada.shows("Messages: Private ones and tags"));
    ada.click("Messages: Private ones and tags");
    pause(300);
    ada.picture("settings");
    ada.press("keep-running");
    ada.key("escape");
    // SAFETY: a message without pointers.
    let close = || unsafe { PostMessageW(Some(ada.window("Earlybird")), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    close();
    until("it explains", || ada.part("keep-running").is_some());
    ada.press("keep-running");
    until("the window has gone", || ada.windows_called(|called| called == "Earlybird").is_empty());

    say(&bo, "nothing much");
    say(&bo, "@everyone dinner");
    until("Ada is told", || ada.said("notice: Bo mentioned everyone in #general, Friends | @everyone dinner"));
    say(&bo, "@ada are you there");
    until("and once more", || ada.said("notice: Bo mentioned you in #general, Friends | @Ada are you there"));
    say(&bo, "never mind");
    pause(A_WHILE);
    assert!(!ada.said("nothing much") && !ada.said("never mind"), "those named nobody");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_window_of_its_own_needs_no_pop_up() {
    let (bo, ada) = two("tags-beside");
    ada.click("Channel general");
    pause(300);
    ada.press("pop-out");
    until("there is a second window", || ada.windows() == 2);
    ada.click("Channel other");
    pause(300);
    ada.turn_to(1);
    // The list opens there too.
    ada.write("@b");
    until("Bo can be picked there", || ada.shows("Tag Bo"));
    ada.key("tab");
    say(&ada, "hello");
    until("Bo gets it", || bo.shows("Ada: @Bo hello"));
    say(&bo, "@ada hello");
    until("Ada reads it", || ada.shows("Bo: @Ada hello"));
    say(&bo, "@ada again");
    until("and that", || ada.shows("Bo: @Ada again"));
    pause(A_WHILE);
    assert_eq!(pop_ups(&ada), 0);
}
