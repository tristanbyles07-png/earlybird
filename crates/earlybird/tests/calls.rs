//! Calls, on screen: how loud each person is, and guests. Every copy talks in a made-up voice and plays nothing. Run it
//! with
//!
//! `cargo test -p earlybird --features driver --test calls -- --ignored --nocapture --test-threads=1`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1200, 780);

fn go_in(desk: &Desk) {
    desk.click("Voice channel Lounge");
    until("in the call", || desk.shows("Voice connected: Lounge · Friends"));
}

/// How someone is listed in a voice channel, whether or not they are speaking.
fn lists(desk: &Desk, label: &str) -> bool {
    desk.shows(label) || desk.shows(&format!("{label}, speaking"))
}

fn open_profile(desk: &Desk, label: &str) {
    let speaking = format!("{label}, speaking");
    until("their profile opens", || {
        // They start and stop speaking all the time.
        let now = if desk.shows(&speaking) { &speaking } else { label };
        desk.try_click(now);
        pause(250);
        desk.part("profile").is_some()
    });
}

#[test]
#[ignore = "opens two copies of the app on the desktop"]
fn each_person_has_a_volume_that_is_remembered() {
    let ada = Desk::open("calls", "ada", SIZE, &[]);
    let bo = Desk::open("calls", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    go_in(&ada);
    until("no volume for someone who is not in the call", || lists(&ada, "Ada in voice"));
    go_in(&bo);
    until("Ada sees Bo", || lists(&ada, "Bo in voice"));

    open_profile(&ada, "Bo in voice");
    let percent = |wanted: &str| ada.part("volume-text-0").is_some_and(|text| text.label == wanted);
    until("Bo is as loud as they are", || percent("100%"));
    assert!(ada.part("volume-text-1").is_none(), "Bo shares no screen");
    ada.click_across("Volume of Bo's voice", 0.75);
    until("Bo is turned up", || percent("150%"));
    ada.key("left");
    ada.key("left");
    until("and down a little with the keyboard", || percent("140%"));
    ada.picture("volume");
    ada.click("Mute Bo's voice for you");
    until("Bo is not heard", || percent("0%"));
    ada.click("Unmute Bo's voice for you");
    until("Bo is as loud as before", || percent("140%"));
    ada.key("escape");
    until("the profile closes", || ada.part("profile").is_none());

    // The next time they meet.
    bo.click("Leave voice");
    until("Bo is gone", || !lists(&ada, "Bo in voice"));
    ada.click("Leave voice");
    pause(500);
    go_in(&ada);
    go_in(&bo);
    until("Ada sees Bo again", || lists(&ada, "Bo in voice"));
    open_profile(&ada, "Bo in voice");
    until("it was remembered", || percent("140%"));
}

#[test]
#[ignore = "opens two copies of the app on the desktop"]
fn noise_cancelling_can_be_chosen_in_a_call() {
    let ada = Desk::open("calls", "noise", SIZE, &[]);
    let bo = Desk::open("calls", "listener", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    go_in(&ada);
    go_in(&bo);
    let heard = |now: &str| until(now, || bo.shows("Ada in voice, speaking"));
    heard("Bo hears Ada");

    let open_settings = || {
        ada.key("ctrl-,");
        until("the settings open", || ada.shows("Voice and screen"));
        ada.click("Voice and screen");
        until("the page opens", || ada.shows("Settings: Voice and screen"));
        pause(300);
    };
    let means = |words: &str| ada.part("noise-meaning").is_some_and(|text| text.label.contains(words));
    open_settings();
    assert!(means("takes out all but voices"), "strong, unless told otherwise");
    ada.picture("noise-cancelling");
    for (choice, meaning) in [
        ("Off", "hear everything around you"),
        ("Standard", "Takes out steady noise"),
        ("Strong", "takes out all but voices"),
        ("Off", "hear everything around you"),
    ] {
        ada.click(&format!("Noise cancelling: {choice}"));
        until(choice, || means(meaning));
        // Longer than anyone still shows as speaking once they have stopped.
        pause(600);
        heard(choice);
    }
    ada.key("escape");
    pause(300);
    open_settings();
    assert!(means("hear everything around you"), "it is remembered");
}

/// Opens the settings for voice and screen.
fn open_voice_settings(desk: &Desk) {
    desk.key("ctrl-,");
    until("the settings open", || desk.shows("Voice and screen"));
    desk.click("Voice and screen");
    until("the page opens", || desk.shows("Settings: Voice and screen"));
    pause(300);
}

/// Whether something can be seen, and is not scrolled away.
fn in_sight(desk: &Desk, label: &str) -> bool {
    desk.called(label).is_some_and(|found| found.visible)
}

/// Picks another device from one of the two lists.
fn pick(desk: &Desk, list: &str, now: &str, wanted: &str) {
    desk.click(&format!("{list}: {now}"));
    until("the list opens at the one in use", || in_sight(desk, now) && desk.called(now).unwrap().checked);
    pause(300);
    let [from, to] = [now, wanted].map(|label| desk.called(label).unwrap().top);
    // Of those above it, one sees half a line at the most.
    if to < from || !in_sight(desk, wanted) {
        desk.scroll(now, if to < from { -2000 } else { 2000 });
        pause(300);
        until("one scrolls to the other", || in_sight(desk, wanted));
    }
    desk.click(wanted);
    until("it is chosen", || desk.shows(&format!("{list}: {wanted}")) && desk.called(wanted).is_none());
}

#[test]
#[ignore = "opens a copy of the app on the desktop"]
fn a_microphone_and_headphones_are_picked_from_lists() {
    let mut ada = Desk::open("calls", "devices", SIZE, &[]);
    ada.go_by("Ada");
    open_voice_settings(&ada);
    let [first, last] = [1, 12].map(|n| format!("Microphone {n} (made up for tests)"));
    let place = |label: &str| ada.called(label).unwrap_or_else(|| panic!("{label} is not shown"));
    let both = ["Microphone: System default", "Headphones or speakers: System default"];
    assert!(both.map(place).iter().all(|list| list.height < 40.), "they take up a line");

    ada.click(both[0]);
    until("the list opens", || in_sight(&ada, &first));
    pause(300);
    ada.picture("microphones");
    assert!(place("System default").checked && !place(&last).visible, "there is more to it than one sees");
    ada.key("escape");
    until("the list closes", || !ada.shows(&first));
    pick(&ada, "Microphone", "System default", &last);
    pick(&ada, "Headphones or speakers", "System default", "Headphones 3 (made up for tests)");
    ada.key("escape");
    pause(300);
    open_voice_settings(&ada);
    pick(&ada, "Headphones or speakers", "Headphones 3 (made up for tests)", "Headphones 5 (made up for tests)");
    pick(&ada, "Microphone", &last, "System default");

    ada.resize((900, 560));
    pause(500);
    let both = ["Microphone: System default", "Headphones or speakers: Headphones 5 (made up for tests)"];
    let [microphone, headphones] = both.map(|label| ada.called(label).unwrap());
    assert_eq!(microphone.top, headphones.top, "side by side in the smallest window as well");
    assert!(microphone.left + microphone.width < headphones.left);
    assert!(headphones.left + headphones.width < ada.shape().0);
    ada.click(both[1]);
    pause(500);
    ada.picture("smallest-window");
}

#[test]
#[ignore = "opens two copies of the app on the desktop"]
fn we_hear_ourselves_and_set_what_is_cut() {
    let ada = Desk::open("calls", "tester", SIZE, &[]);
    let bo = Desk::open("calls", "friend", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    open_voice_settings(&ada);
    let cut = || -> i32 {
        let text = ada.part("cut").unwrap().label;
        text.strip_prefix('−').unwrap().strip_suffix(" dB").unwrap().parse().unwrap()
    };
    let automatic = || ada.called("Automatic").unwrap().checked;
    assert!(automatic() && cut() == 60 && ada.part("friends-hear").is_none());

    // The made-up voice speaks all the time, and is about as loud as anyone.
    ada.click("Test my sound");
    until("a sound to know the headphones by", || ada.said("chime: Join"));
    until("the voice comes through", || ada.shows("Friends hear this."));
    until("the handle moves by itself", || cut() < 57);
    ada.picture("test");
    until("Ada gets to hear it, though it never stops", || ada.shows("This is what friends hear."));
    until("and can speak again", || ada.shows("Friends hear this."));
    ada.click_across("What is cut", 0.99);
    until("all of it is cut, and Ada hears what came before", || ada.shows("This is what friends hear."));
    ada.picture("test-hearing");
    until("nothing comes through", || ada.shows("Friends hear nothing."));
    assert!(!automatic() && cut() == 11, "it stays where one puts it");
    ada.picture("test-cut");
    ada.key("left");
    until("one can move it with the keyboard", || cut() == 12);
    ada.click_across("What is cut", 0.3);
    until("less is cut", || cut() == 59 && ada.shows("Friends hear this."));
    ada.click("Automatic");
    until("it moves by itself again", || automatic() && cut() < 57);
    ada.click("Stop the test");
    until("the test is over", || ada.shows("Test my sound") && ada.part("friends-hear").is_none());

    // In a call, it holds for the others at once.
    ada.key("escape");
    pause(300);
    go_in(&ada);
    go_in(&bo);
    let heard = |what: &str| until(what, || bo.shows("Ada in voice, speaking"));
    // Longer than anyone still shows as speaking once they have stopped.
    let quiet = |what: &str| {
        pause(900);
        assert!((0..20).all(|_| bo.shows("Ada in voice")), "{what}");
        println!("ok   {what}");
    };
    heard("Bo hears Ada");
    open_voice_settings(&ada);
    until("the gauge shows what goes on in the call", || cut() < 57);
    ada.click_across("What is cut", 0.99);
    quiet("Bo hears nothing");
    ada.click_across("What is cut", 0.3);
    heard("Bo hears Ada again");
    ada.click("Test my sound");
    until("Ada tests the sound in the call", || ada.shows("Friends hear this."));
    quiet("Bo hears nothing of that");
    ada.picture("test-in-a-call");
    ada.click("Stop the test");
    heard("Bo hears Ada after the test");
    ada.click("Test my sound");
    quiet("Bo hears nothing of another one");
    ada.key("escape");
    heard("it ended when Ada left the page");

    // Every microphone has a place of its own for the handle.
    open_voice_settings(&ada);
    assert!(!automatic() && cut() == 59, "it is remembered");
    let [first, second] = [1, 2].map(|n| format!("Microphone {n} (made up for tests)"));
    pick(&ada, "Microphone", "System default", &second);
    until("another microphone starts afresh", || automatic() && cut() < 57);
    pick(&ada, "Microphone", &second, &first);
    until("the one that is the default is as it was, by its own name too", || !automatic() && cut() == 59);
    heard("Bo still hears Ada");
}

#[test]
#[ignore = "opens three copies of the app on the desktop"]
fn a_guest_comes_into_the_call_and_is_put_out() {
    let ada = Desk::open("calls", "host", SIZE, &[]);
    let bo = Desk::open("calls", "member", SIZE, &[]);
    let cy = Desk::open("calls", "guest", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    cy.go_by("Cy");
    ada.meet(&bo);
    go_in(&ada);
    go_in(&bo);

    ada.click("Invite a guest");
    until("there is an invitation", || ada.part("invite-code").is_some());
    let code = ada.part("invite-code").unwrap().label;
    assert!(code.starts_with("Earlybird/+"), "{code}");
    ada.picture("invite-a-guest");
    ada.key("escape");

    cy.add("add-join");
    cy.write(&code);
    cy.key("enter");
    until("Cy is let in", || cy.shows("Voice connected: Lounge · Friends, as a guest"));
    until("Cy sees who is there", || ["Cy", "Ada", "Bo"].iter().all(|name| lists(&cy, &format!("{name} in voice"))));
    until("Ada and Bo see Cy", || [&ada, &bo].iter().all(|desk| lists(desk, "Cy in voice, a guest")));
    assert!(!cy.shows("Soundboard") && !cy.shows("Invite a guest") && !cy.shows("Voice channel Lounge"));
    pause(400);
    cy.picture("in-the-call");
    ada.picture("with-a-guest");

    // Bo looks after nobody and did not let Cy in.
    open_profile(&bo, "Cy in voice, a guest");
    until("Bo has a volume for Cy", || bo.part("volume-text-0").is_some());
    assert!(!bo.shows("Put out of the call"));
    bo.key("escape");
    open_profile(&ada, "Cy in voice, a guest");
    pause(300);
    ada.picture("guest-profile");
    ada.click("Put out of the call");
    until("Cy is out", || cy.shows("Create a server") && !cy.shows("Voice connected: Lounge · Friends, as a guest"));
    until("nobody sees Cy", || [&ada, &bo].iter().all(|desk| !lists(desk, "Cy in voice, a guest")));
    pause(300);
    cy.picture("put-out");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_key_is_held_to_talk() {
    let [ada, bo] = ["ada", "bo"].map(|name| Desk::open("key-to-talk", name, SIZE, &[]));
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.key("escape");
    pause(300);
    go_in(&ada);
    go_in(&bo);
    // Longer than anyone still shows as speaking once they have stopped.
    let quiet = |what: &str| {
        pause(900);
        assert!((0..20).all(|_| bo.shows("Ada in voice")), "{what}");
        println!("ok   {what}");
    };
    let heard = |what: &str| until(what, || bo.shows("Ada in voice, speaking"));
    heard("Bo hears Ada");
    open_voice_settings(&ada);
    ada.click("You are heard: While you hold a key");
    until("there is a key", || ada.part("key-to-talk").is_some());
    quiet("Bo hears nothing while it is not held");
    ada.picture("settings");
    ada.press("key-to-talk");
    until("it waits for a key", || ada.shows("Key to talk: Press a key…"));
    // Holds the right Ctrl key, as far as tests are concerned.
    ada.key("f7");
    until("that is the one", || ada.part("key-to-talk").is_some() && !ada.shows("Key to talk: Press a key…"));
    heard("Bo hears Ada while it is held");
    ada.key("f7");
    quiet("Bo hears nothing once Ada lets go");
    ada.click("You are heard: When you speak");
    heard("talking is enough again");
}
