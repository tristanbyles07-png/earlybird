//! Running a server together: roles, private channels, threads, channels for events, rules, looking before joining,
//! saying why someone is put out, and keeping a server in a file. Used by people in real windows on this computer.
//!
//! `cargo test -p earlybird --features driver --test servers -- --ignored --nocapture`

mod desk;

use desk::{Desk, pause, until};

const SIZE: (u32, u32) = (1280, 860);

/// Picks something from the server's menu, or from its settings if it is only there.
fn menu(desk: &Desk, item: &str) {
    desk.click("Server menu");
    until("the menu is open", || desk.shows("Server settings"));
    pause(200);
    if !desk.shows(item) {
        desk.click("Server settings");
        until("the settings are open", || desk.shows(item));
    }
    desk.click(item);
    pause(300);
}

/// Has the server written to a file.
fn save(desk: &Desk) {
    desk.click("Server menu");
    until("the menu is open", || desk.shows("Server settings"));
    pause(200);
    if desk.shows("Save to a file") {
        return desk.click("Save to a file");
    }
    desk.click("Server settings");
    until("the settings are open", || desk.shows("Save a copy"));
    desk.click("Save a copy");
    until("it can be saved", || desk.part("save-copy").is_some());
    desk.press("save-copy");
    pause(300);
    desk.key("escape");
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
    until("the role is there", || ada.shows("See as Night owls"));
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
    ada.click("Where we play on Fridays");
    ada.write("Films and games after dark.");
    ada.click("Be kind.");
    ada.write("No spoilers.");
    ada.press("save-about");
    pause(400);
    ada.key("escape");
    pause(200);
    let code = ada.invite();
    let cy = Desk::open("servers", "cy", SIZE, &[]);
    cy.go_by("Cy");
    cy.add("add-join");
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
    menu(&bo, "Roles");
    until("Bo has a say in roles", || bo.part("new-role").is_some());
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_server_has_all_its_settings_in_one_place() {
    let ada = Desk::open("settings", "ada", SIZE, &[]);
    let bo = Desk::open("settings", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);

    // Somebody who looks after nothing reads what there is to read.
    menu(&bo, "People");
    let open = |desk: &Desk, page: &str| {
        desk.click(page);
        until("the page is open", || desk.shows(&format!("Server settings: {page}")));
        pause(200);
    };
    for page in ["Roles", "People", "Emoji, stickers and sounds", "Events", "About and rules", "Save a copy", "Leave"] {
        open(&bo, page);
        bo.picture(&format!("reads-{}", page.to_lowercase().replace([' ', ','], "-")));
    }
    for page in ["Name and view", "Channels", "Message filter"] {
        assert!(!bo.shows(page), "{page} is not for Bo");
    }
    assert!(bo.part("new-role").is_none() && bo.part("save-about").is_none());
    bo.key("escape");
    until("Bo is back", || bo.shows("Channel general"));
    assert!(!bo.shows("Server settings: Leave"));

    // Another name, and another view.
    menu(&ada, "Name and view");
    ada.press("server-name");
    overwrite(&ada, "Night shift");
    ada.press("save-name");
    // A new server starts with any of the views.
    let view = ["Sea after rain", "Hills at dawn"].into_iter().find(|view| ada.shows(view)).unwrap();
    ada.click(view);
    until("the view is chosen", || ada.shows(&format!("{view}, chosen")));
    pause(400);
    ada.picture("name-and-view");
    bo.click("Home");
    until("Bo has the new name", || bo.shows("Server Night shift"));
    bo.go_to("Night shift");

    // Two roles, given with one click each.
    open(&ada, "Roles");
    for name in ["Night owls", "Early birds"] {
        ada.press("new-role");
        pause(300);
        ada.write(name);
        ada.picture("new-role");
        ada.press("save-role");
        until("the role is there", || ada.shows(&format!("See as {name}")));
    }
    ada.click("Give Bo Early birds");
    until("Bo has it", || ada.shows("Take Early birds from Bo"));
    ada.click("Move Early birds up");
    pause(300);
    ada.picture("roles");
    open(&ada, "People");
    ada.click("Give Bo Night owls");
    until("Bo has both", || ada.shows("Take Night owls from Bo") && ada.shows("Take Early birds from Bo"));
    ada.picture("people");
    until("Bo stands under the first", || bo.shows("EARLY BIRDS — 1"));

    // Channels are renamed where they are listed.
    open(&ada, "Channels");
    ada.click("Name of general");
    overwrite(&ada, "The Lobby");
    ada.key("enter");
    until("Bo sees it", || bo.shows("Channel the-lobby"));
    ada.press("more-chat");
    pause(400);
    ada.write("owls only");
    ada.click("For Night owls");
    ada.press("add-channel");
    until("it is in the list", || ada.shows("Name of owls-only") && bo.shows("Channel owls-only"));
    ada.picture("channels");

    open(&ada, "Emoji, stickers and sounds");
    ada.picture("extras");
    open(&ada, "Message filter");
    ada.click("No links");
    ada.press("save-rules");
    pause(400);
    ada.picture("filter");
    // Its last owner stays, until there is another.
    open(&ada, "Leave");
    ada.picture("leave");
    ada.press("pick-owner");
    until("people are there to pick from", || ada.shows("Server settings: People"));
    ada.key("escape");
    until("Ada is back", || ada.shows("Channel the-lobby") && !ada.shows("Server settings: People"));
    say(&bo, "see www.example.com");
    pause(400);
    assert!(!ada.shows("Bo: see www.example.com"), "links are refused");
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
    // In its own colour: the heading, or in Skies a line beside its people.
    let heading = ada.select("label:\"SHEEP — 1\"").pop().unwrap();
    let green = |[r, g, b]: [u8; 3]| g > 150 && g - r.min(g) > 80 && g - b.min(g) > 40;
    pause(500); // The pop-up fades away.
    until("it stands out in green", || {
        let shot = ada.picture("under-it");
        let below = [0.75, 1.5];
        below.iter().any(|down| (0..200).filter(|x| green(shot.at(&heading, f64::from(*x) / 200., *down))).count() > 1)
    });
    tool(&bo, "Ada: baa", "delete");
    bo.key("enter");
    until("Bo may delete what Ada wrote", || !ada.shows("Ada: baa"));

    // Another name, and everything an admin may do.
    menu(&ada, "Roles");
    ada.click("Role Sheep");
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
    save(&ada);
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
    cy.add("add-saved");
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
    save(&ada);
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
    ada.add("add-saved");
    until("it was hers", || ada.part("bring-back").is_some());
    pause(300);
    ada.picture("hers");
    ada.press("bring-back");
    until("it is back", || ada.shows("Ada: before the crash"));
    // Writing waits, or what she said after the file was made would be lost.
    until("she is told to wait", || ada.part("catching-up").is_some());
    ada.picture("waiting");
    // Over the internet they would find each other. Here, an invite says where Bo is.
    let code = bo.invite();
    ada.add("add-join");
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
    ada.key("escape");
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
    ada.go_to("Friends");
    bo.go_to("Friends");
    pause(300);

    // Someone looks, and does not join.
    let code = ada.invite();
    let cy = Desk::open("order", "cy", SIZE, &[]);
    cy.go_by("Cy");
    let try_code = |button: &str| {
        cy.add("add-join");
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

#[test]
#[ignore = "opens windows on this desktop"]
fn servers_are_dragged_into_order() {
    let ada = Desk::open("dragging", "ada", (1280, 800), &[]);
    ada.go_by("Ada");
    for name in ["Climbing", "Family", "Friends"] {
        ada.click("Home");
        ada.add("add-create");
        ada.write(name);
        ada.key("enter");
        until("there is another server", || ada.shows("Channel general"));
        pause(300);
    }
    /// From left to right in Skies, and from top to bottom in the plain design.
    fn order(desk: &Desk) -> String {
        let mut servers: Vec<_> = ["Climbing", "Family", "Friends"]
            .iter()
            .filter_map(|name| {
                let found = desk.select(&format!("label:\"Server {name}\"")).pop()?;
                Some((if desk.in_skies() { found.left } else { found.top } as i64, *name))
            })
            .collect();
        servers.sort();
        servers.into_iter().map(|(_, name)| name).collect::<Vec<_>>().join(" ")
    }
    let drag = |desk: &Desk, one: &str, on: &str| {
        desk.tell(&format!("drag label:\"Server {one}\" to label:\"Server {on}\""));
        // Where a panel would say what it is.
        desk.tell("move 640 10");
    };
    ada.click("Home");
    until("by name, at first", || order(&ada) == "Climbing Family Friends");
    drag(&ada, "Friends", "Climbing");
    until("the last one is first", || order(&ada) == "Friends Climbing Family");
    drag(&ada, "Friends", "Climbing");
    until("one further", || order(&ada) == "Climbing Friends Family");
    drag(&ada, "Climbing", "Family");
    until("and the first is last", || order(&ada) == "Friends Family Climbing");
    ada.picture("dragged");

    let data = ada.close();
    let ada = Desk::open_with(data, "dragging", "ada", (1280, 800), &[]);
    until("it is open again", || ada.shows("Home"));
    ada.click("Home");
    until("it stays that way", || order(&ada) == "Friends Family Climbing");
    ada.click("Server Family");
    until("a click still opens one", || ada.shows("Channel general"));
}

/// Finds something from anywhere, by part of its name.
fn find(desk: &Desk, words: &str) {
    desk.key("ctrl-k");
    pause(500);
    desk.write(words);
    pause(200);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn all_is_found_and_nothing_written_is_lost() {
    let ada = Desk::open("finding", "ada", SIZE, &[]);
    let bo = Desk::open("finding", "bo", SIZE, &[]);
    ada.go_by("Ada");
    bo.go_by("Bo");
    ada.meet(&bo);

    find(&ada, "sou");
    assert!(ada.shows("Sounds on Settings"));
    ada.picture("found");
    ada.key("enter");
    until("a page of the settings is open", || ada.shows("Settings: Sounds"));
    find(&ada, "friends about");
    ada.key("enter");
    until("a page about the server is open", || ada.shows("Server settings: About and rules"));
    pause(400);

    // Written, and left without saving it.
    ada.click("Where we play on Fridays");
    ada.write("We play on Mondays");
    pause(300);
    ada.key("escape");
    until("back at the conversation", || !ada.shows("Server settings: About and rules"));
    assert!(ada.select("label:\"We play on Mondays\"").is_empty());
    pause(700);
    ada.picture("not-saved");
    menu(&ada, "Roles");
    until("another page has it marked", || ada.shows("Not saved yet"));
    ada.picture("marked");
    ada.click("About and rules");
    until("it is still there", || {
        ada.select("role:multilinetextinput").iter().any(|area| area.value == "We play on Mondays")
    });
    assert!(!ada.shows("Not saved yet"), "it is the page that is open");
    ada.press("save-about");
    until("it is saved", || ada.shows("Saved"));
    ada.click("Roles");
    pause(300);
    assert!(!ada.shows("Not saved yet"));
    ada.key("escape");
    pause(300);

    find(&ada, "bo");
    ada.click("Bo on Write to them");
    until("a conversation with Bo", || ada.shows("Conversation Bo"));
}
