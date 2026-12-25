//! Birds and moods: making one that friends see, being away or not to be disturbed, and falling asleep.

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 800);

/// Opens her own profile, where one says whether one can be reached.
fn profile(desk: &Desk) {
    desk.click("Your profile");
    until("her profile opens", || desk.part("change-bird").is_some());
    pause(300);
}

/// What someone else reads on Ada's profile.
fn reads(desk: &Desk, words: &str) -> bool {
    desk.shows(words)
}

/// Whether Ada's bird is red in the list of people.
fn is_red(desk: &Desk) -> bool {
    let member = desk.called("Member Ada").expect("she is listed");
    let shot = desk.picture("her-bird");
    let of_head = |x: u32, y: u32| shot.at(&member, f64::from(x) * 2. / member.width, f64::from(y) / 25.);
    let spots = (3..23).flat_map(|x| (5..22).map(move |y| (x, y)));
    let red = spots.filter(|(x, y)| {
        let [red, green, blue] = of_head(*x, *y);
        red > 130 && red > green.saturating_add(60) && red > blue.saturating_add(60)
    });
    red.count() > 60
}

#[test]
#[ignore = "opens two copies of the app on the desktop"]
fn a_bird_is_made_and_seen_by_friends() {
    let mut ada = Desk::open("birds", "ada", SIZE, &[]);
    let bo = Desk::open("birds", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.key("escape");

    profile(&ada);
    ada.picture("profile");
    ada.press("change-bird");
    until("the page opens", || ada.shows("Settings: Your bird"));
    until("she starts as a crow", || ada.shows("Bird: Crow, chosen"));
    pause(500);
    ada.picture("maker");
    assert!(ada.shows("Hat: None, chosen"));
    ada.click("Bird: Cardinal");
    until("it is one", || ada.shows("Bird: Cardinal, chosen"));
    ada.scroll("Bird: Cardinal, chosen", 300);
    pause(400);
    ada.click("Hat: Crown");
    until("it wears it", || ada.shows("Hat: Crown, chosen"));
    pause(500);
    ada.picture("cardinal");
    for mood in ["Away", "Do not disturb"] {
        ada.click(&format!("Look at it: {mood}"));
        until("it is looked at", || ada.shows(&format!("Look at it: {mood}, chosen")));
        pause(900);
        ada.picture("looked-at");
    }
    // Nobody sees it yet.
    pause(300);
    assert!(!is_red(&bo));
    ada.press("save-bird");
    until("it is saved", || ada.part("save-bird").is_some_and(|save| save.label == "Saved"));
    pause(1500);
    assert!(is_red(&bo), "Bo does not see it");

    // What is not saved can be undone.
    ada.press("surprise");
    until("something else is there", || ada.part("undo-bird").is_some());
    pause(500);
    ada.picture("surprise");
    ada.press("undo-bird");
    until("it is a cardinal again", || ada.shows("Bird: Cardinal, chosen") && ada.shows("Hat: Crown, chosen"));
    ada.scroll("Hat: Crown, chosen", 2000);
    pause(400);
    ada.picture("maker-below");
    ada.resize((760, 620));
    pause(600);
    ada.picture("maker-small");
}

#[test]
#[ignore = "opens two copies of the app on the desktop"]
fn moods_are_told_and_nothing_disturbs() {
    let ada = Desk::open("moods", "ada", SIZE, &[]);
    let bo = Desk::open("moods", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    ada.key("escape");
    if !bo.in_skies() {
        // A note lies over her there, which goes by itself.
        pause(6000);
    }
    bo.click("Member Ada");
    until("Bo looks at her", || bo.shows("Profile of Ada"));
    assert!(!reads(&bo, "Away"));

    // Falling asleep: only after the time that was chosen, and it ends by itself.
    let quiet = |seconds: u32| std::fs::write(ada.data().join("quiet"), seconds.to_string()).unwrap();
    quiet(4 * 60);
    pause(1500);
    assert!(!reads(&bo, "Away"));
    quiet(5 * 60);
    until("she sleeps", || reads(&bo, "Away"));
    pause(900);
    bo.picture("asleep");
    quiet(0);
    until("she is awake", || !reads(&bo, "Away"));

    profile(&ada);
    ada.click("Fall asleep after: 10 minutes");
    quiet(6 * 60);
    pause(1500);
    assert!(!reads(&bo, "Away"));

    // Not to be disturbed: that stays, and nothing pops up.
    ada.click("Do not disturb");
    until("it is chosen", || ada.shows("Do not disturb, chosen"));
    until("Bo reads it", || reads(&bo, "Do not disturb"));
    pause(900);
    ada.picture("not-disturbed");
    bo.picture("not-disturbed");
    quiet(60 * 60);
    pause(1500);
    assert!(reads(&bo, "Do not disturb") && !reads(&bo, "Away"));
    quiet(0);
    ada.press("change-bird");
    until("a page is over the chat", || ada.shows("Settings: Your bird"));
    bo.key("escape");
    pause(300);
    bo.click("Message #general");
    bo.write("@Ada are you there?");
    bo.key("escape");
    bo.key("enter");
    pause(1500);
    assert!(!ada.said("pop-up: ") && !ada.said("notice: "));
    ada.key("escape");
    until("it is there to be read", || ada.shows("Bo: @Ada are you there?"));

    // Away for as long as one likes. That is told, but keeps nothing away.
    profile(&ada);
    ada.click("Away");
    until("it is chosen", || ada.shows("Away, chosen"));
    ada.click("Away for: 30 minutes");
    pause(500);
    ada.picture("away");
    ada.press("change-bird");
    until("a page is over the chat again", || ada.shows("Settings: Your bird"));
    bo.click("Member Ada");
    until("Bo reads it", || reads(&bo, "Away"));
    bo.key("escape");
    pause(300);
    bo.click("Message #general");
    bo.write("@Ada still away?");
    bo.key("escape");
    bo.key("enter");
    // In her window, or by Windows if that is not in use.
    until("she is told", || ada.said("pop-up: Bo mentioned you") || ada.said("notice: Bo mentioned you"));
}
