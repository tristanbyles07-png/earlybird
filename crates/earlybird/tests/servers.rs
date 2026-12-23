//! Running a server together: roles, private channels, threads, channels for events, rules, looking before joining,
//! saying why someone is put out, and keeping a server in a file. Used by people in real windows on this computer.
//!
//! `cargo test -p earlybird --features driver --test servers -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 860);

/// Picks something from the server's menu.
fn menu(desk: &Desk, item: &str) {
    desk.click("Server menu");
    until("the menu is open", || desk.shows(item));
    desk.click(item);
    pause(300);
}

/// Writes in the open channel.
fn say(desk: &Desk, words: &str) {
    desk.write(words);
    desk.key("enter");
    pause(150);
}

/// Points at a message and presses one of its tools.
fn tool(desk: &Desk, message: &str, tool: &str) {
    desk.tell(&format!("move label:\"{message}\""));
    until("its tools show", || desk.part(tool).is_some());
    desk.press(tool);
    pause(250);
}

/// Puts other words where there are some.
fn overwrite(desk: &Desk, words: &str) {
    desk.key("ctrl-a");
    desk.write(words);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_server_is_run_together() {
    let ada = Desk::open("servers", "ada", SIZE, &[]);
    let bo = Desk::open("servers", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);

    // A role, made and given.
    menu(&ada, "Roles");
    ada.press("new-role");
    pause(400);
    ada.write("Night owls");
    ada.click("Colour #B86BFF");
    ada.click("Fades into #1ABC9C");
    ada.click("Look after channels");
    ada.click("List them apart");
    pause(200);
    ada.picture("role");
    ada.press("save-role");
    until("the role is there", || ada.shows("Role Night owls"));
    ada.picture("roles");
    ada.key("escape");
    pause(200);
    ada.click("Member Bo");
    until("Bo's profile is open", || ada.shows("Profile of Bo"));
    ada.press("roles");
    until("the role can be given", || ada.shows("Night owls"));
    ada.click("1 week");
    ada.click("Night owls");
    pause(300);
    ada.picture("given");
    ada.key("escape");
    pause(200);
    // Not from the list of members: the note that Bo joined is over it for a while.
    bo.click("Your profile");
    until("Bo sees the role", || {
        bo.part("held-0").is_some_and(|role| role.label.starts_with("Role Night owls until "))
    });
    bo.picture("profile");
    bo.key("escape");
    pause(200);

    // Bo may now add channels. One is for night owls alone.
    bo.click("Add a channel");
    pause(400);
    bo.write("night room");
    bo.click("For Night owls");
    pause(200);
    bo.picture("new-channel");
    bo.press("add-channel");
    until("Bo is in it", || bo.shows("Channel night-room"));
    until("Ada, an admin, has it too", || ada.shows("Channel night-room"));
    pause(400);
    say(&bo, "only owls here");
    bo.picture("private-channel");
    ada.click("Channel night-room");
    until("Ada reads it", || ada.shows("Bo: only owls here"));
    ada.click("Channel general");

    // A thread, and an answer to two messages.
    bo.click("Channel general");
    say(&bo, "who is up for a film");
    say(&bo, "or a game");
    until("Ada hears it", || ada.shows("Bo: or a game"));
    tool(&ada, "Bo: who is up for a film", "reply");
    tool(&ada, "Bo: or a game", "reply");
    ada.picture("answering");
    say(&ada, "both");
    until("Bo is answered", || bo.shows("Ada: both"));
    tool(&bo, "Bo: who is up for a film", "start-thread");
    bo.write("Which film");
    bo.key("enter");
    until("the thread is open", || bo.shows("Thread Which film"));
    pause(400);
    say(&bo, "the one with the owl");
    bo.picture("thread");
    until("Ada sees the thread", || ada.shows("Thread Which film, 1 message"));
    ada.tell("move 700 60");
    pause(200);
    ada.picture("thread-chip");
    ada.click("Threads");
    until("Ada has the list", || ada.part("thread-0").is_some());
    pause(300);
    ada.picture("threads");
    ada.press("thread-0");
    until("Ada is in the thread", || ada.shows("Bo: the one with the owl"));
    ada.click("Channel general");

    // Something planned, with a channel that opens for it.
    menu(&ada, "Events");
    ada.press("plan");
    pause(400);
    ada.write("Film night");
    let soon = chrono::Local::now() + chrono::Duration::minutes(5);
    for (hint, words) in [("2027-01-31", soon.format("%Y-%m-%d")), ("20:00", soon.format("%H:%M"))] {
        ada.click(hint);
        overwrite(&ada, &words.to_string());
    }
    ada.click("A text channel of its own");
    pause(200);
    ada.picture("plan");
    ada.press("save-event");
    until("it is planned", || ada.shows("Event Film night"));
    ada.key("escape");
    until("its channel is open", || ada.shows("Channel film-night") && bo.shows("Channel film-night"));

    // Rules, and someone who looks before joining.
    menu(&ada, "About and rules");
    ada.press("change-about");
    pause(400);
    ada.click("Where we play on Fridays");
    ada.write("Films and games after dark.");
    ada.click("Be kind.");
    ada.write("No spoilers.");
    ada.press("save-about");
    pause(400);
    ada.click("Invite people");
    until("there is an invite", || ada.part("invite-code").is_some());
    let code = ada.part("invite-code").unwrap().label;
    ada.key("escape");
    let cy = Desk::open("servers", "cy", SIZE, &[]);
    cy.go_by("Cy");
    cy.click("Create or join");
    until("Cy can choose", || cy.part("add-join").is_some());
    cy.press("add-join");
    pause(300);
    cy.write(&code);
    cy.press("look-first");
    until("Cy sees the server", || cy.shows("Looking at Friends") && cy.shows("No spoilers."));
    cy.picture("look");
    assert!(!ada.shows("Member Cy"), "only looking");
    cy.press("enter");
    until("Cy has joined", || cy.shows("Voice channel Lounge") && ada.shows("Member Cy"));
    pause(500);
    assert!(!cy.shows("Channel night-room"), "it is not for Cy");

    // Seeing the server as a role, then as oneself.
    menu(&ada, "Roles");
    ada.click("See as Night owls");
    until("Ada sees it as a night owl", || ada.shows("Seen as Night owls"));
    ada.picture("seen-as");
    ada.press("stop-seeing");
    until("Ada is herself again", || !ada.shows("Seen as Night owls"));

    // Put out, and told why.
    ada.click("Member Cy");
    until("Cy's profile is open", || ada.part("kick").is_some());
    ada.press("kick");
    pause(300);
    ada.write("spoilers");
    ada.key("enter");
    until("Cy is out", || !cy.shows("Voice channel Lounge"));
    pause(500);
    cy.picture("told-why");

    // Two owners, so that one may leave.
    ada.click("Member Bo");
    until("Bo can be made an owner", || ada.part("owner").is_some());
    ada.press("owner");
    pause(300);
    ada.key("enter");
    until("Bo has a say in roles", || {
        bo.click("Server menu");
        pause(200);
        let there = bo.shows("Roles");
        bo.key("escape");
        pause(100);
        there
    });
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_server_is_kept_in_a_file() {
    let folder = tempfile::TempDir::new().unwrap();
    let place = |path: &std::path::Path| [("EARLYBIRD_TEST_SHARE", path.display().to_string())];
    let ada = Desk::open("servers", "saver", SIZE, &place(folder.path()));
    let bo = Desk::open("servers", "other", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    say(&ada, "remember this");
    until("Bo has it", || bo.shows("Ada: remember this"));
    menu(&ada, "Save to a file");
    let files = || -> Vec<_> { std::fs::read_dir(folder.path()).unwrap().map(|f| f.unwrap().path()).collect() };
    until("two files are written", || files().len() == 2);
    pause(300);
    ada.picture("saved");
    let end = |end: &str| files().into_iter().find(|f| f.extension().is_some_and(|e| e == end)).unwrap();
    let words = std::fs::read_to_string(end("txt")).unwrap();
    assert!(words.contains("remember this"), "{words}");

    // Someone who was never on it can only start another like it.
    let cy = Desk::open("servers", "starter", SIZE, &place(&end("earlybird")));
    cy.go_by("Cy");
    cy.click("Create or join");
    until("Cy can choose", || cy.part("add-saved").is_some());
    cy.press("add-saved");
    until("the file is read", || cy.part("start-like").is_some());
    assert!(cy.part("bring-back").is_none());
    cy.picture("file");
    cy.press("start-like");
    until("Cy has one like it", || cy.shows("Voice channel Lounge"));
    pause(300);
    assert!(!cy.shows("Ada: remember this"));
    cy.picture("like-it");
}
