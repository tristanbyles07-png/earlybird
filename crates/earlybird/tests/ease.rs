//! What makes Earlybird easier to use: another size for everything, colours that stand out, getting around by keyboard,
//! going back, and what is new in a conversation. Used in real windows on this computer.
//!
//! `cargo test -p earlybird --features driver --test ease -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 860);

fn say(desk: &Desk, words: &str) {
    desk.write(words);
    desk.key("enter");
    pause(150);
}

fn settings(desk: &Desk, page: &str) {
    desk.key("ctrl-,");
    until("the settings open", || desk.shows(page));
    desk.click(page);
    until("the page opens", || desk.shows(&format!("Settings: {page}")));
    pause(300);
}

/// Turns the wheel down the page until this shows.
fn reach(desk: &Desk, label: &str) {
    for _ in 0..12 {
        // What is further down is there already, out of sight.
        if desk.called(label).is_some_and(|it| it.top > 80. && it.top + it.height < f64::from(SIZE.1) - 90.) {
            return;
        }
        desk.tell("scroll 760 450 0 -250");
        pause(150);
    }
    panic!("there is no {label} on the page");
}

/// How much larger than usual everything in the window is, by how little of it there is room for.
fn is_times(desk: &Desk, times: f64) -> bool {
    let wide = desk.shape().0;
    // Windows counts its dots per inch in whole numbers.
    (wide * times / f64::from(SIZE.0) - 1.).abs() < 0.008
}

#[test]
#[ignore = "opens windows on this desktop"]
fn everything_can_be_larger() {
    let ada = Desk::open("sizes", "ada", SIZE, &[]);
    ada.go_by("Ada");
    ada.add("add-create");
    ada.write("Friends");
    ada.key("enter");
    until("there is a server", || ada.shows("Voice channel Lounge"));
    pause(500);
    say(&ada, "how does this look?");
    assert!(is_times(&ada, 1.));

    // With the keys, up and down and back.
    ada.key("ctrl-=");
    until("it is a little larger", || is_times(&ada, 1.1));
    ada.key("ctrl-=");
    until("and larger still", || is_times(&ada, 1.25));
    pause(400);
    ada.picture("larger");
    ada.key("ctrl-0");
    until("as before", || is_times(&ada, 1.));
    ada.key("ctrl--");
    until("smaller", || is_times(&ada, 0.9));
    pause(300);
    ada.picture("smaller");
    ada.key("ctrl-0");

    // In the settings, where what was chosen shows.
    settings(&ada, "Ease of use");
    ada.picture("page");
    ada.click("Size: 125 percent");
    until("it is larger", || is_times(&ada, 1.25));
    pause(400);
    ada.picture("page-larger");
    ada.click("Stronger contrast");
    pause(500);
    ada.picture("page-stronger");
    ada.key("escape");
    pause(500);
    ada.picture("stronger");

    // What one clicks is where it is seen.
    ada.click("Channel general");
    say(&ada, "still here");
    until("it is said", || ada.shows("Ada: still here"));

    // It is the same the next time, and the window as large as it was.
    pause(1500);
    let ada = Desk::open_as_it_was(ada.close(), "sizes", "ada-again");
    until("she is back", || ada.shows("Ada: still here"));
    until("everything is as large as before", || is_times(&ada, 1.25));
    pause(500);
    ada.picture("back");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn the_keyboard_reaches_everything() {
    let ada = Desk::open("keyboard", "ada", SIZE, &[]);
    let bo = Desk::open("keyboard", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.in_front();
    for words in ["one", "two", "three"] {
        say(&bo, words);
    }
    until("Ada reads it", || ada.shows("Bo: three"));
    let on = |words: &str| ada.part("said").is_some_and(|said| said.label == words);

    // From where one writes back to the messages, and up and down among them.
    ada.key("shift-f6");
    until("the newest is picked", || on("Bo: three"));
    ada.key("up");
    until("the one above", || on("Bo: two"));
    pause(300);
    ada.picture("picked");
    ada.key("home");
    until("the first", || on("Bo: one"));
    ada.key("end");
    until("the last", || on("Bo: three"));
    // Enter answers.
    ada.key("up");
    ada.key("enter");
    pause(200);
    say(&ada, "to that one");
    until("Bo sees what was answered", || bo.shows("Ada: to that one"));
    // Tab goes to the buttons over it, and Enter presses the one that has the ring.
    ada.key("shift-f6");
    ada.key("up");
    until("Bo's last", || on("Bo: three"));
    ada.key("tab");
    until("the first button", || ada.called("React with 👍").is_some_and(|button| button.focused));
    pause(200);
    ada.picture("buttons");
    ada.key("enter");
    until("Bo sees it", || bo.shows("👍 1"));
    ada.key("escape");
    until("back to writing", || on("What was said here"));

    // The other parts of the window, and what is in them.
    ada.key("f6");
    // The driver cannot say what has the keyboard there, so what Enter opens has to.
    pause(400);
    ada.picture("people");
    ada.key("tab");
    ada.key("enter");
    until("Bo's profile opens", || ada.part("message").is_some());
    ada.key("escape");
    pause(300);
    say(&ada, "and back");
    until("one can write at once", || bo.shows("Ada: and back"));
}

#[test]
#[ignore = "opens windows on this desktop"]
fn one_can_go_back_and_see_what_is_new() {
    let ada = Desk::open("new", "ada", SIZE, &[]);
    let bo = Desk::open("new", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.in_front();
    say(&bo, "before");
    until("Ada reads it", || ada.shows("Bo: before"));
    assert!(ada.part("new-from-here").is_none(), "she was there");

    // A few that fit on the screen: nothing sends her up to them.
    settings(&ada, "Sounds");
    say(&bo, "just this");
    say(&bo, "and that");
    pause(600);
    ada.key("alt-left");
    until("a line says where it begins", || ada.part("new-from-here").is_some_and(|line| line.visible));
    pause(600);
    assert!(ada.part("first-new").is_none(), "they are all in sight");
    ada.picture("new-in-sight");

    settings(&ada, "Sounds");
    for n in 1..=30 {
        say(&bo, &format!("while you were away {n}"));
    }
    pause(1000);
    ada.key("alt-left");
    until("she is back in the channel", || ada.shows("Bo: while you were away 30"));
    until("how much is new", || ada.part("first-new").is_some());
    pause(300);
    ada.picture("new-above");
    ada.press("first-new");
    until("from where on it is new", || {
        ada.part("new-from-here").is_some_and(|line| line.visible && line.label == "30 new messages")
    });
    pause(300);
    ada.picture("new-from-here");
    assert!(ada.part("first-new").is_none());

    // While she reads there, more is said below.
    say(&bo, "one more");
    say(&bo, "and another");
    until("she is told", || ada.called("2 new messages").is_some());
    pause(300);
    ada.picture("new-below");
    ada.press("newest");
    until("she sees it", || ada.shows("Bo: and another"));
    // Whoever answers has read it.
    say(&ada, "all read");
    until("the line is gone", || ada.part("new-from-here").is_none());

    ada.key("alt-right");
    until("forward to the settings", || ada.shows("Settings: Sounds"));
    ada.key("alt-home");
    until("home", || !ada.shows("Channel general"));
    ada.key("alt-left");
    until("back once more", || ada.shows("Settings: Sounds"));
}

#[test]
#[ignore = "opens windows on this desktop"]
fn keys_can_be_chosen() {
    let ada = Desk::open("keys", "ada", SIZE, &[]);
    ada.go_by("Ada");
    ada.add("add-create");
    ada.write("Friends");
    ada.key("enter");
    until("there is a server", || ada.shows("Voice channel Lounge"));

    settings(&ada, "Key binds");
    ada.picture("page");
    let choose = |what: &str, now: &str, key: &str| {
        reach(&ada, &format!("Key for {what}: {now}"));
        ada.click(&format!("Key for {what}: {now}"));
        until("it waits for a key", || ada.shows(&format!("Key for {what}: Press a key…")));
        ada.key(key);
    };
    // Not one that does something else, or one to write with.
    choose("Settings", "Ctrl+,", "ctrl-k");
    let taken = "Ctrl+K is taken: Find a server, channel, person or setting. Change that one first.";
    until("that one is taken", || ada.shows(taken));
    pause(300);
    ada.picture("taken");
    choose("Settings", "Ctrl+,", "m");
    let writes = "You need this one to write. Hold Ctrl or Alt with it, or choose F1 to F12.";
    until("that one is for writing", || ada.shows(writes));
    choose("Settings", "Ctrl+,", "escape");
    until("nothing has changed", || ada.shows("Key for Settings: Ctrl+,") && !ada.shows(writes));
    choose("Settings", "Ctrl+,", "f9");
    until("there is a new one", || ada.shows("Key for Settings: F9"));
    choose("Search what was said", "Ctrl+F", "delete");
    until("and none for the other", || ada.shows("Key for Search what was said: No key"));
    pause(300);
    ada.picture("chosen");

    let ada = Desk::open_as_it_was(ada.close(), "keys", "ada-again");
    until("she is back", || ada.shows("Voice channel Lounge"));
    pause(500);
    ada.key("ctrl-,");
    pause(500);
    assert!(!ada.shows("Settings: You"), "the old key still opens the settings");
    ada.key("f9");
    until("the new one opens the settings", || ada.shows("Settings: You"));
    ada.click("Key binds");
    until("the page opens", || ada.shows("Settings: Key binds"));
    reach(&ada, "Key for Settings: F9");
    ada.click("Back to Ctrl+,");
    until("the usual one is back", || ada.shows("Key for Settings: Ctrl+,"));

    // Whichever program is in front. The key is one that tests pretend to hold.
    let anywhere = "Mute or unmute, anywhere";
    ada.tell("scroll 760 450 0 5000");
    pause(200);
    ada.click(&format!("Key for {anywhere}: No key"));
    until("it waits for a key", || ada.shows(&format!("Key for {anywhere}: Press a key…")));
    ada.key("f7");
    pause(200);
    ada.key("f7");
    until("it is the one that was held", || ada.shows(&format!("Key for {anywhere}: Right Ctrl")));
    pause(300);
    ada.picture("anywhere");
    ada.key("escape");
    pause(300);
    ada.key("f7");
    pause(300);
    ada.key("f7");
    pause(200);
    assert!(!ada.said("chime: Off"), "it only works in a call");
    ada.click("Voice channel Lounge");
    until("in the call", || ada.shows("Voice connected: Lounge · Friends"));
    pause(500);
    ada.key("f7");
    until("she is muted", || ada.shows("Unmute (Ctrl+Shift+M)"));
    until("and hears it", || ada.said("chime: Off at 65%"));
    pause(400);
    assert!(ada.shows("Unmute (Ctrl+Shift+M)"), "holding it changes nothing");
    ada.key("f7");
    pause(400);
    assert!(ada.shows("Unmute (Ctrl+Shift+M)"), "and neither does letting go");
    ada.key("f7");
    until("she is heard again", || ada.shows("Mute (Ctrl+Shift+M)"));
    until("and hears that too", || ada.said("chime: On at 65%"));
}
