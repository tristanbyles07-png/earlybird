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
