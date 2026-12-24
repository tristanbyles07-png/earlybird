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

    cy.click("Create or join");
    until("Cy can choose", || cy.part("add-join").is_some());
    cy.press("add-join");
    pause(300);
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
