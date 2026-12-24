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
    // The list may still be moving, so keep pointing, as a hand would.
    until("its tools show", || {
        desk.tell(&format!("move label:\"{message}\""));
        pause(50);
        desk.part(tool).is_some()
    });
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
fn a_role_is_made_for_someone_and_changed() {
    let ada = Desk::open("servers", "shepherd", SIZE, &[]);
    let bo = Desk::open("servers", "sheep", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);
    say(&ada, "baa");
    until("Bo has it", || bo.shows("Ada: baa"));

    // From Bo's profile: a new role, and then Bo's roles again to give it.
    until("Ada has Bo's roles", || {
        ada.try_click("Member Bo");
        pause(200);
        ada.part("roles").is_some()
    });
    ada.press("roles");
    until("a role can be added", || ada.part("add-role").is_some());
    ada.press("add-role");
    pause(400);
    ada.write("Sheep");
    ada.click("Colour #2ECC71");
    ada.click("Delete messages");
    ada.press("save-role");
    until("it can be given", || ada.shows("Sheep"));
    ada.click("Sheep");
    pause(300);
    ada.key("escape");
    for desk in [&ada, &bo] {
        until("Bo stands under it", || desk.shows("SHEEP — 1") && desk.shows("ONLINE — 1"));
    }
    // In its own colour.
    let heading = ada.select("label:\"SHEEP — 1\"").pop().unwrap();
    let green = |[r, g, b]: [u8; 3]| g > 150 && g - r.min(g) > 80 && g - b.min(g) > 40;
    pause(500); // The pop-up fades away.
    until("its heading is green", || {
        let shot = ada.picture("under-it");
        (0..200).filter(|across| green(shot.at(&heading, f64::from(*across) / 200., 0.75))).count() > 5
    });
    tool(&bo, "Ada: baa", "delete");
    bo.key("enter");
    until("Bo may delete what Ada wrote", || !ada.shows("Ada: baa"));

    // Another name, and everything an admin may do.
    menu(&ada, "Roles");
    ada.click("Change Sheep");
    pause(400);
    overwrite(&ada, "Shepherds");
    ada.click("All of it");
    pause(200);
    ada.picture("all-of-it");
    ada.press("save-role");
    until("it has another name", || bo.shows("SHEPHERDS — 1"));
    menu(&bo, "Roles");
    until("Bo looks after roles too", || bo.part("new-role").is_some());
    bo.picture("looks-after-roles");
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

/// Someone's PC breaks. They have a backup of who they are, and a server in a file.
#[test]
#[ignore = "opens windows on this desktop"]
fn a_server_is_brought_back() {
    let folder = tempfile::TempDir::new().unwrap();
    let place = |path: &std::path::Path| [("EARLYBIRD_TEST_SHARE", path.display().to_string())];
    let ada = Desk::open("back", "ada", SIZE, &place(folder.path()));
    ada.go_by("Ada");
    let kept = ada.close();
    // Who she is, before there was any server: what a backup gives back.
    let backup = std::rc::Rc::new(tempfile::TempDir::new().unwrap());
    for file in std::fs::read_dir(kept.path()).unwrap().map(|file| file.unwrap()) {
        if file.file_type().unwrap().is_file() {
            std::fs::copy(file.path(), backup.path().join(file.file_name())).unwrap();
        }
    }

    let ada = Desk::open_with(kept, "back", "ada", SIZE, &place(folder.path()));
    until("Ada is home", || ada.shows("Create a server"));
    let bo = Desk::open("back", "bo", SIZE, &[]);
    bo.go_by("Bo");
    ada.meet(&bo);
    say(&ada, "before the crash");
    until("Bo has it", || bo.shows("Ada: before the crash"));
    menu(&ada, "Save to a file");
    let saved = || {
        let mut files = std::fs::read_dir(folder.path()).unwrap().map(|file| file.unwrap().path());
        files.find(|file| file.extension().is_some_and(|end| end == "earlybird"))
    };
    until("there is a file", || saved().is_some());
    pause(300);
    say(&ada, "after the file was made");
    until("Bo has that too", || bo.shows("Ada: after the file was made"));
    drop(ada.close());
    let from = std::time::Instant::now();
    until("Bo sees her go", || bo.shows("OFFLINE — 1"));
    println!("gone after {:?}", from.elapsed());

    let ada = Desk::open_with(backup, "back", "ada-again", SIZE, &place(&saved().unwrap()));
    until("Ada is home again", || ada.shows("Create a server"));
    ada.click("Create or join");
    until("she can choose", || ada.part("add-saved").is_some());
    ada.press("add-saved");
    until("it was hers", || ada.part("bring-back").is_some());
    pause(300);
    ada.picture("hers");
    ada.press("bring-back");
    until("it is back", || ada.shows("Ada: before the crash"));
    // Writing waits, or what she said after the file was made would be lost.
    until("she is told to wait", || ada.part("catching-up").is_some());
    ada.picture("waiting");
    // Over the internet they would find each other. Here, an invite says where Bo is.
    bo.click("Invite people");
    until("there is an invite", || bo.part("invite-code").is_some());
    let code = bo.part("invite-code").unwrap().label;
    bo.key("escape");
    ada.click("Create or join");
    until("she can choose", || ada.part("add-join").is_some());
    ada.press("add-join");
    pause(300);
    ada.write(&code);
    ada.key("enter");
    until("she catches up with Bo", || ada.shows("Ada: after the file was made") && ada.part("catching-up").is_none());
    pause(300);
    say(&ada, "back again");
    until("Bo hears from her", || bo.shows("Ada: back again"));
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_server_is_kept_in_order() {
    let ada = Desk::open("order", "ada", SIZE, &[]);
    let bo = Desk::open("order", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);

    // Two channels that are open now, and one that opens tomorrow.
    let now = chrono::Local::now();
    let (soon, tomorrow) = (now + chrono::Duration::minutes(5), now + chrono::Duration::days(1));
    menu(&ada, "Events");
    for (name, starts, kind) in [("Quiz", soon, "voice"), ("Film", soon, "text"), ("Picnic", tomorrow, "voice")] {
        ada.press("plan");
        pause(400);
        ada.write(name);
        for (hint, words) in [("2027-01-31", starts.format("%Y-%m-%d")), ("20:00", starts.format("%H:%M"))] {
            ada.click(hint);
            overwrite(&ada, &words.to_string());
        }
        ada.click(&format!("A {kind} channel of its own"));
        pause(200);
        ada.press("save-event");
        until("it is planned", || ada.shows(&format!("Event {name}")));
        pause(300);
    }
    ada.picture("planned");
    ada.key("escape");
    until("the first is open", || bo.shows("Voice channel Quiz"));
    assert!(!bo.shows("Voice channel Picnic"), "that is tomorrow");
    bo.click("Voice channel Quiz");
    until("Bo is in it", || bo.shows("Voice connected: Quiz · Friends"));
    bo.press("leave-voice");

    // Called off, what was said stays, and nobody adds to it.
    bo.click("Channel film");
    pause(300);
    say(&bo, "I bring popcorn");
    ada.press("events");
    until("the film is there", || ada.shows("Call off Film"));
    ada.click("Call off Film");
    until("Ada is asked", || ada.shows("Call it off"));
    ada.click("Call it off");
    until("Bo is told", || bo.part("closed").is_some());
    assert!(bo.shows("Bo: I bring popcorn"));
    bo.picture("called-off");

    // Two things answered at once, in private.
    ada.click("Member Bo");
    until("Bo's profile is open", || ada.part("message").is_some());
    ada.press("message");
    pause(400);
    say(&ada, "which film");
    say(&ada, "and when");
    bo.click("Home");
    until("Bo has both", || bo.shows("Conversation Ada"));
    bo.click("Conversation Ada");
    until("Bo sees both", || bo.shows("Ada: which film") && bo.shows("Ada: and when"));
    tool(&bo, "Ada: which film", "reply");
    tool(&bo, "Ada: and when", "reply");
    bo.picture("answers-two");
    say(&bo, "it is off");
    until("Ada is answered", || ada.shows("Bo: it is off"));
    pause(300);
    ada.picture("answered");
    ada.click("Server Friends");
    bo.click("Server Friends");
    pause(300);

    // Someone looks, and does not join.
    ada.click("Invite people");
    until("there is an invite", || ada.part("invite-code").is_some());
    let code = ada.part("invite-code").unwrap().label;
    ada.key("escape");
    let cy = Desk::open("order", "cy", SIZE, &[]);
    cy.go_by("Cy");
    let try_code = |button: &str| {
        cy.click("Create or join");
        until("Cy can choose", || cy.part("add-join").is_some());
        cy.press("add-join");
        pause(300);
        cy.write(&code);
        cy.press(button);
    };
    try_code("look-first");
    until("Cy sees the server", || cy.shows("Looking at Friends"));
    cy.press("not-now");
    until("Cy is home", || cy.shows("Create a server") && !cy.shows("Server Friends"));
    try_code("ok");
    until("Cy has joined", || cy.shows("Voice channel Lounge") && ada.shows("Member Cy"));

    // Banned for good, whatever code they have.
    ada.click("Member Cy");
    until("Cy's profile is open", || ada.part("ban").is_some());
    ada.press("ban");
    pause(300);
    ada.write("too loud");
    ada.key("enter");
    until("Cy is out", || !cy.shows("Server Friends") && !ada.shows("Member Cy"));
    pause(300);
    cy.picture("banned");
    pause(700);
    try_code("ok");
    pause(2500);
    assert!(!cy.shows("Voice channel Lounge") && !ada.shows("Member Cy"), "a ban holds");
    cy.picture("still-out");

    // An owner steps down once there is another.
    ada.click("Member Bo");
    until("Bo can be made an owner", || ada.part("owner").is_some());
    ada.press("owner");
    pause(300);
    ada.key("enter");
    pause(500);
    ada.click("Member Ada");
    until("Ada can step down", || ada.shows("Step down as owner"));
    ada.press("owner");
    pause(300);
    ada.key("enter");
    pause(500);
    ada.click("Member Bo");
    until("she has no say over Bo any more", || ada.part("profile").is_some());
    assert!(ada.part("owner").is_none() && ada.part("ban").is_none());
}
