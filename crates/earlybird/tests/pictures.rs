//! Takes the pictures shown in the README, from three copies of the app on this computer. What they say is made up. Run
//! it when the look has changed, look at the pictures, then copy them with `scripts/pictures.ps1`.
//!
//! `cargo test -p earlybird --features driver --test pictures -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 800);

/// Has someone say something, and waits until everyone has it.
fn say(who: &Desk, name: &str, text: &str, everyone: &[&Desk]) {
    who.write(text);
    who.key("enter");
    for desk in everyone {
        until("it arrives", || desk.shows(&format!("{name}: {text}")));
    }
    pause(150);
}

/// Has someone react to a message.
fn react(who: &Desk, message: &str, emoji: &str) {
    who.click(message);
    until("there are tools", || who.shows(&format!("React with {emoji}")));
    who.click(&format!("React with {emoji}"));
    pause(200);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn pictures_for_the_readme() {
    let ada = Desk::open("pictures", "ada", SIZE, &[]);
    let bo = Desk::open("pictures", "bo", SIZE, &[]);
    let cleo = Desk::open("pictures", "cleo", SIZE, &[]);
    let everyone = [&ada, &bo, &cleo];
    ada.go_by("Ada");
    bo.go_by("Bo");
    cleo.go_by("Cleo");
    ada.meet(&bo);
    ada.click("Invite people");
    until("there is an invite", || ada.part("invite-code").is_some());
    let code = ada.part("invite-code").unwrap().label;
    ada.key("escape");
    cleo.click("Create or join");
    until("Cleo can choose", || cleo.part("add-join").is_some());
    cleo.press("add-join");
    pause(300);
    cleo.write(&code);
    cleo.key("enter");
    until("everyone is here", || everyone.iter().all(|d| d.shows("Member Ada") && d.shows("Member Cleo")));

    for channel in ["film-club", "recipes"] {
        ada.click("Add a channel");
        pause(400);
        ada.write(channel);
        ada.key("enter");
        until("there is another channel", || ada.shows(&format!("Channel {channel}")));
        pause(400);
    }
    for desk in everyone {
        until("everyone has it", || desk.shows("Channel general"));
        desk.click("Channel general");
    }
    pause(400);
    say(&ada, "Ada", "Morning! Who is up for a film on Friday?", &everyone);
    say(&bo, "Bo", "Me. I vote for something with subtitles", &everyone);
    say(&cleo, "Cleo", "In, as long as it is not three hours again", &everyone);
    say(&ada, "Ada", "Ninety minutes, promise. I will share my screen in Lounge at eight", &everyone);
    say(&cleo, "Cleo", "Perfect. I am bringing popcorn 🍿", &everyone);
    react(&bo, "Ada: Morning! Who is up for a film on Friday?", "👍");
    react(&cleo, "Ada: Morning! Who is up for a film on Friday?", "👍");
    react(&ada, "Cleo: Perfect. I am bringing popcorn 🍿", "🎉");
    // Until what was said on the way here has faded.
    pause(6000);
    ada.picture("chat");

    for desk in everyone {
        desk.click("Voice channel Lounge");
        until("in the call", || desk.shows("Voice connected: Lounge · Friends"));
    }
    ada.click("Share screen (Ctrl+Shift+S)");
    until("there is a preview", || ada.part("preview").is_some());
    pause(900);
    ada.picture("go-live");
    ada.click("Go live");
    bo.click("Watch Ada's screen");
    cleo.click("Watch Ada's screen");
    until("both watch", || ada.shows("Sharing Test pattern, 2 watching"));
    pause(2500);
    ada.picture("call");
}
