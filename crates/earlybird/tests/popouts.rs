//! Windows beside the main one, on screen: a conversation of its own, and the call in a small one. Run it with
//!
//! `cargo test -p earlybird --features driver --test popouts -- --ignored --nocapture --test-threads=1`

mod desk;

use desk::{Desk, pause, until};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};
use windows::core::BOOL;

const SIZE: (u32, u32) = (1100, 720);
const MAIN: usize = 0;
const OTHER: usize = 1;

/// Closes the window a program has by this title, as its cross does.
fn close(program: u32, title: &str) {
    unsafe extern "system" fn note(window: HWND, windows: LPARAM) -> BOOL {
        // SAFETY: `windows` is the list below, which outlives the enumeration.
        unsafe { (*(windows.0 as *mut Vec<HWND>)).push(window) };
        true.into()
    }
    let mut windows: Vec<HWND> = Vec::new();
    // SAFETY: plain calls, with buffers that outlive them.
    unsafe { EnumWindows(Some(note), LPARAM(&raw mut windows as isize)) }.unwrap();
    let ours = windows.into_iter().filter(|window| {
        let (mut owner, mut text) = (0, [0; 64]);
        // SAFETY: as above.
        let length = unsafe {
            GetWindowThreadProcessId(*window, Some(&mut owner));
            GetWindowTextW(*window, &mut text)
        };
        owner == program && String::from_utf16_lossy(&text[..length as usize]) == title
    });
    let ours: Vec<HWND> = ours.collect();
    assert_eq!(ours.len(), 1, "one window is called {title}");
    // SAFETY: a message without pointers.
    unsafe { PostMessageW(Some(ours[0]), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
}

fn say(desk: &Desk, words: &str) {
    desk.write(words);
    desk.key("enter");
    pause(150);
}

/// Points at a message and presses one of its tools.
fn tool(desk: &Desk, message: &str, tool: &str) {
    // The list may still be moving, so keep pointing, as a hand would.
    until("its tools show", || {
        desk.tell(&format!("move label:\"{message}\""));
        pause(50);
        desk.part(tool).is_some()
    });
    desk.press(tool);
    pause(250);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_conversation_has_its_own_window() {
    let ada = Desk::open("popouts", "ada", SIZE, &[]);
    let bo = Desk::open("popouts", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.key("escape");
    ada.click("Channel general");
    say(&ada, "hello from the main window");
    until("Bo reads it", || bo.shows("Ada: hello from the main window"));

    // What is half written stays where it is.
    ada.write("a draft");
    ada.press("pop-out");
    until("there is a second window", || ada.windows() == 2);
    // Once more brings that one forward, and opens no other.
    ada.key("ctrl-shift-o");
    pause(400);
    assert_eq!(ada.windows(), 2);
    ada.turn_to(OTHER);
    until("it shows the conversation", || ada.shows("Ada: hello from the main window"));
    assert!(ada.part("pop-out").is_none() && !ada.shows("Voice channel Lounge"));

    // The main window goes elsewhere. The other one still writes where it says it does.
    ada.turn_to(MAIN);
    ada.click("Home");
    pause(300);
    ada.click("Notes to self");
    pause(300);
    ada.turn_to(OTHER);
    say(&ada, "hello from the small window");
    until("Bo reads that too", || bo.shows("Ada: hello from the small window"));
    until("so does the window", || ada.shows("Ada: hello from the small window"));
    ada.turn_to(MAIN);
    assert!(!ada.shows("Ada: hello from the small window"), "it was not written in the notes");
    ada.turn_to(OTHER);

    say(&bo, "nice window");
    until("what Bo says arrives there", || ada.shows("Bo: nice window"));
    tool(&ada, "Bo: nice window", "reply");
    say(&ada, "is it not");
    until("Bo is answered", || bo.shows("Ada: is it not"));
    tool(&ada, "Ada: is it not", "edit");
    ada.key("ctrl-a");
    say(&ada, "it is");
    until("Bo sees the change", || bo.shows("Ada: it is"));
    ada.picture("own-window");

    // Anywhere else opens in the main window.
    ada.click("Profile of Bo");
    until("Bo's profile opens", || ada.part("profile").is_some());
    pause(300);
    ada.press("message");
    pause(500);
    assert!(ada.shows("Bo: nice window"), "this window stays with its conversation");
    ada.turn_to(MAIN);
    until("the main window goes to Bo", || ada.shows("Conversation Bo"));
    say(&ada, "just for you");
    bo.click("Home");
    until("Bo gets it", || bo.shows("Conversation Ada"));
    ada.picture("main-window");

    // Without its channel, the window has nothing to show.
    ada.click("Server Friends");
    pause(300);
    ada.click("Add a channel");
    pause(400);
    ada.write("other");
    ada.key("enter");
    until("there is another channel", || ada.shows("Channel other"));
    ada.click("Channel general");
    pause(300);
    ada.press("remove-channel");
    until("she is asked", || ada.shows("Remove"));
    ada.click("Remove");
    until("the window goes", || ada.windows() == 1);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn the_call_has_a_small_window() {
    let ada = Desk::open("small-call", "ada", SIZE, &[]);
    let bo = Desk::open("small-call", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.key("escape");
    ada.click("Voice channel Lounge");
    until("Ada is in", || ada.part("small-call").is_some());
    ada.press("small-call");
    until("there is a second window", || ada.windows() == 2);
    ada.turn_to(OTHER);
    let there =
        |name: &str| ada.shows(&format!("{name} in the call")) || ada.shows(&format!("{name} in the call, speaking"));
    until("Ada is in it", || there("Ada"));
    let height = ada.shape().1;
    bo.click("Voice channel Lounge");
    until("so is Bo", || there("Bo"));
    until("it makes room", || ada.shape().1 > height);
    ada.click("Mute");
    until("Ada is muted", || ada.shows("Unmute"));
    until("and Bo knows", || bo.shows("Ada in voice, muted"));
    let (_, tall) = ada.shape();
    assert!(tall < 300., "it is small: {tall}");
    ada.picture("call");
    ada.click("Leave the call");
    until("it goes with the call", || ada.windows() == 1);
    ada.turn_to(MAIN);
    until("Ada has left", || ada.part("leave-voice").is_none());
    until("Bo sees her go", || !bo.shows("Ada in voice, muted"));

    // The app closes with the main window, whatever else is open.
    ada.click("Channel general");
    pause(300);
    ada.press("pop-out");
    until("there is a window", || ada.windows() == 2);
    ada.turn_to(MAIN);
    close(ada.process_id(), "Earlybird");
    until("the app has closed", || ada.ended());
}
