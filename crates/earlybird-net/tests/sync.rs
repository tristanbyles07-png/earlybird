//! Real connections between copies on this computer. Nothing leaves it.

mod people;

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use earlybird_core::share::gather;
use earlybird_core::{
    Archive, AssetKind, Backup, Bird, FriendNews, Part, PictureId, Pictures, RoleInfo, ServerId, Shared, Standing,
    VideoFrame, now_ms,
};
use earlybird_net::{Ask, Client, DownloadState, Mood, Status, Update};
use people::{channel, friends, join, key, lounge, members, open, person, say, texts, wait};
use tempfile::TempDir;

#[test]
fn three_friends_see_the_same_conversation() {
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let server = ada.create_server("Friends").unwrap();
    say(&ada, server, "before anyone joined");
    join(&bo, &ada, server);
    assert_eq!(texts(&bo, server), ["before anyone joined"]);
    wait("presence", || ada.is_online(&key(&bo)) && bo.is_online(&key(&ada)));

    say(&bo, server, "hello");
    wait("Bo's message to reach Ada", || texts(&ada, server).len() == 2);

    // Invited by someone other than the owner.
    let (_c, cy) = person("Cy");
    join(&cy, &bo, server);
    wait("Ada to learn about Cy", || members(&ada, server) == 3);
    say(&cy, server, "hi all");
    wait("Cy's message everywhere", || texts(&ada, server).len() == 3 && texts(&bo, server).len() == 3);
    assert_eq!(texts(&ada, server), texts(&cy, server));
}

#[test]
fn messages_sent_while_away_arrive_later() {
    let (_a, ada) = person("Ada");
    let (b, bo) = person("Bo");
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    let bo_key = key(&bo);
    drop(bo);
    wait("Ada to notice Bo left", || !ada.is_online(&bo_key));
    say(&ada, server, "while you were out");
    let bo = open(b.path());
    wait("the missed message", || texts(&bo, server) == ["while you were out"]);
}

#[test]
fn a_private_channel_comes_and_goes_with_the_role() {
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let (_c, cy) = person("Cy");
    let server = friends(&[&ada, &bo, &cy]);
    let mut role = None;
    let add = |node: &mut earlybird_core::Node| node.set_role(server, None, RoleInfo::new("crew", 0xFF8800));
    ada.act(server, |node| add(node).inspect(|event| role = Some(event.id()))).unwrap();
    let role = role.unwrap();
    // For a moment only: nobody has to be there to take it back.
    let until = now_ms() + 4000;
    ada.act(server, |node| node.give_role(server, role, key(&bo), Some(until))).unwrap();
    let channel = ada.arrange(|node| node.start_channel(server, "crew-only", vec![role])).unwrap();
    ada.act(channel, |node| node.post(channel, channel, "for the crew", None)).unwrap();
    let said = |client: &Client| -> Vec<String> {
        let node = client.node();
        node.server(&channel).map_or_else(Vec::new, |s| s.messages(&channel).iter().map(|m| m.text.clone()).collect())
    };
    wait("Bo to read it", || said(&bo) == ["for the crew"]);
    wait("the role to run out", || bo.node().talks().is_empty());
    assert!(now_ms() >= until);
    ada.act(channel, |node| node.post(channel, channel, "Bo is gone", None)).unwrap();

    // The role again brings the channel back, and what is said from then on.
    ada.act(server, |node| node.give_role(server, role, key(&bo), None)).unwrap();
    wait("Bo to be back", || bo.node().talks() == [channel]);
    bo.act(channel, |node| node.post(channel, channel, "back", None)).unwrap();
    wait("Ada to hear it", || said(&ada).last().is_some_and(|text| text == "back"));
    assert_eq!(said(&bo), ["for the crew", "back"]);
    assert!(cy.node().talk(&channel).is_none(), "Cy has not even heard of it");
}

#[test]
fn a_server_is_looked_at_and_then_joined() {
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let server = ada.create_server("Friends").unwrap();
    say(&ada, server, "come in");
    let invite = |client: &Client| {
        let code = client.invite_code(server).unwrap();
        client.read_invite(&code).recv_blocking().unwrap().unwrap()
    };
    bo.look(invite(&ada)).unwrap();
    wait("the server to arrive", || bo.node().looking_at(&server).is_some());
    assert_eq!(texts(&bo, server), ["come in"]);
    // It stays up to date meanwhile.
    say(&ada, server, "are you there?");
    wait("news", || texts(&bo, server).len() == 2);
    assert_eq!((members(&ada, server), bo.node().my_servers().len()), (1, 0));
    bo.enter(server).unwrap();
    assert_eq!(bo.node().my_servers(), [server]);
    wait("Ada to see Bo", || members(&ada, server) == 2);
    say(&bo, server, "hi");
    wait("Bo's message", || texts(&ada, server).len() == 3);
}

/// The point of everyone keeping a copy: the author need not be there.
#[test]
fn a_restored_backup_connects_as_the_same_person() {
    const PASSPHRASE: &str = "correct horse battery";
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    say(&ada, server, "from the old PC");
    wait("Ada's message to reach Bo", || texts(&bo, server).len() == 1);
    let me = key(&ada);
    let text = ada.node().backup().seal(PASSPHRASE).unwrap();
    drop(ada);
    wait("Bo to notice Ada left", || !bo.is_online(&me));

    // A new PC, where Earlybird has already started as someone new.
    let dir = TempDir::new().unwrap();
    let mut ada = open(dir.path());
    assert_ne!(key(&ada), me);
    ada.restore(&Backup::open(&text, PASSPHRASE).unwrap()).unwrap();
    assert_eq!(key(&ada), me);
    ada.join(&bo.invite_code(server).unwrap()).unwrap();
    wait("the history to come back", || texts(&ada, server) == ["from the old PC"]);
    wait("Bo to see Ada again", || bo.is_online(&me));
    say(&ada, server, "from the new PC");
    wait("Ada's new message to reach Bo", || texts(&bo, server) == ["from the old PC", "from the new PC"]);
    assert_eq!(members(&bo, server), 2);

    // Others can come in through the restored copy, so its address is right.
    let (_c, cy) = person("Cy");
    join(&cy, &ada, server);
    // By now this identity is in use.
    assert!(ada.restore(&cy.node().backup()).is_err());
    assert_eq!(key(&ada), me);
}

/// More history than travels in one piece, so the person coming back sees it arrive bit by bit.
#[test]
fn a_restored_member_waits_for_a_long_history() {
    const PASSPHRASE: &str = "correct horse battery";
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let server = ada.create_server("Friends").unwrap();
    for i in 0..300 {
        say(&ada, server, &format!("{i} {}", "x".repeat(3900)));
    }
    join(&bo, &ada, server);
    say(&bo, server, "mine");
    wait("Bo's message to reach Ada", || texts(&ada, server).len() == 301);
    let me = key(&bo);
    let mine = ada.node().vector(&server)[&me];
    let text = bo.node().backup().seal(PASSPHRASE).unwrap();
    drop(bo);
    wait("Ada to notice Bo left", || !ada.is_online(&me));

    let dir = TempDir::new().unwrap();
    let mut bo = open(dir.path());
    bo.restore(&Backup::open(&text, PASSPHRASE).unwrap()).unwrap();
    let updates = bo.updates();
    bo.join(&ada.invite_code(server).unwrap()).unwrap();
    wait("Bo to be back", || bo.node().my_servers().contains(&server));
    // The moment the server is back, everything is.
    assert_eq!(texts(&bo, server).len(), 301);
    assert_eq!(bo.node().vector(&server)[&me], mine, "Bo said nothing of his own while the history came in");
    wait("the screens to hear of it", || matches!(updates.try_recv(), Ok(Update::Joined(s)) if s == server));
    say(&bo, server, "again");
    wait("Bo's new message to reach Ada", || texts(&ada, server).len() == 302);
    assert_eq!(ada.node().vector(&server)[&me], mine + 1);
}

#[test]
fn a_third_friend_passes_on_what_the_author_sent() {
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let (c, cy) = person("Cy");
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    join(&cy, &ada, server);
    wait("Bo and Cy to connect", || bo.is_online(&key(&cy)) && cy.is_online(&key(&bo)));

    let cy_key = key(&cy);
    drop(cy);
    wait("Ada and Bo to notice Cy left", || !ada.is_online(&cy_key) && !bo.is_online(&cy_key));
    say(&ada, server, "Cy was not here for this");
    wait("Bo to get it", || texts(&bo, server).len() == 1);

    let ada_key = key(&ada);
    drop(ada);
    wait("Bo to notice Ada left", || !bo.is_online(&ada_key));
    let cy = open(c.path());
    wait("Cy to get it from Bo", || texts(&cy, server) == ["Cy was not here for this"]);
}

#[test]
fn a_banned_member_learns_of_it_and_receives_nothing_more() {
    let (_a, ada) = person("Ada");
    let (b, bo) = person("Bo");
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    let bo_key = key(&bo);
    ada.act(server, |node| node.remove_member(server, bo_key, true, "")).unwrap();
    wait("Bo to hear of the ban", || bo.node().my_servers().is_empty());
    say(&ada, server, "not for Bo");
    drop(bo);
    let bo = open(b.path());
    std::thread::sleep(Duration::from_secs(3));
    assert!(texts(&bo, server).is_empty());
}

/// Pictures here are made-up bytes: the network only carries them.
#[test]
fn a_screen_reaches_those_who_watch_it() {
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let (_c, cy) = person("Cy");
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    join(&cy, &ada, server);
    let lounge = lounge(&ada, server);
    ada.join_voice(server, lounge, false, false).unwrap();
    bo.join_voice(server, lounge, false, false).unwrap();
    wait("Ada and Bo to meet", || ada.voice_members(server, lounge).len() == 1);

    let (pictures, queued) = async_channel::bounded(16);
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    ada.start_sharing(queued, 8_000_000, move |ask| {
        assert_eq!(ask, Ask::KeyFrame, "nothing here is slow");
        counted.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    let ada_key = key(&ada);
    wait("Bo to see the share", || bo.sharers(server, lounge) == [ada_key]);
    assert!(cy.watch(ada_key).is_err(), "Cy is not in the channel");

    let seen = bo.watch(ada_key).unwrap();
    wait("Ada to have a watcher", || ada.watchers().0 == 1);
    // Nothing reaches a new watcher until a key frame, which is asked for.
    let picture = |key, time_us, size| Arc::new(VideoFrame { data: vec![time_us as u8; size], key, time_us });
    pictures.send_blocking(picture(false, 1, 100)).unwrap();
    wait("a key frame to be asked for", || asked.load(Ordering::Relaxed) > 0);
    pictures.send_blocking(picture(true, 2, 300_000)).unwrap();
    pictures.send_blocking(picture(false, 3, 20_000)).unwrap();
    wait("the pictures", || seen.len() == 2);
    let first = seen.try_recv().unwrap();
    assert_eq!((first.key, first.time_us, first.data.len()), (true, 2, 300_000));
    assert!(first.data.iter().all(|byte| *byte == 2), "the picture arrived damaged");
    assert_eq!(seen.try_recv().unwrap().time_us, 3);

    let (heard, said) = (bo.share_heard(), ada.share_said());
    wait("the sound", || {
        let _ = said.try_send((5, vec![7; 300]));
        !heard.is_empty()
    });
    assert_eq!(heard.try_recv().unwrap(), (5, vec![7; 300]));
    assert!(cy.share_heard().is_empty(), "only watchers hear it");

    bo.stop_watching();
    wait("Ada to see Bo stop watching", || ada.watchers().0 == 0);
    wait("Bo's stream to close", || seen.is_closed());

    let seen = bo.watch(ada_key).unwrap();
    ada.stop_sharing();
    wait("the share to end", || bo.sharers(server, lounge).is_empty() && bo.watching().is_none());
    assert!(seen.is_closed());
}

#[test]
fn voice_reaches_only_those_in_the_same_channel() {
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let (_c, cy) = person("Cy");
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    join(&cy, &ada, server);
    let lounge = lounge(&ada, server);
    let present = |client: &Client| client.voice_members(server, lounge).len();

    ada.join_voice(server, lounge, false, false).unwrap();
    bo.join_voice(server, lounge, false, false).unwrap();
    wait("Ada and Bo to meet", || present(&ada) == 1 && present(&bo) == 1);
    // Cy is not in the channel but can see who is.
    wait("Cy to see both", || present(&cy) == 2);

    let (at_bo, at_cy, said) = (bo.voice_heard(), cy.voice_heard(), ada.voice_said());
    // The largest packet `earlybird-voice` makes: it has to fit one network packet.
    let largest = vec![9; 1000];
    wait("audio to arrive", || {
        let _ = said.try_send((1, largest.clone(), None));
        !at_bo.is_empty()
    });
    assert_eq!(at_bo.try_recv().unwrap(), (key(&ada), 1, largest));
    assert!(at_cy.is_empty(), "only those in the channel hear");

    bo.set_voice_flags(true, false);
    wait("Ada to see Bo muted", || ada.voice_members(server, lounge).iter().any(|m| m.muted));

    bo.leave_voice();
    wait("Ada to see Bo gone", || present(&ada) == 0);
    while at_bo.try_recv().is_ok() {}
    said.try_send((2, vec![9; 80], None)).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(at_bo.is_empty(), "nothing is sent to someone who left");

    bo.join_voice(server, lounge, false, false).unwrap();
    wait("Bo to be back", || present(&ada) == 1);
    let removed = key(&bo);
    ada.act(server, |node| node.remove_member(server, removed, false, "")).unwrap();
    wait("Bo to be put out", || bo.voice().is_none() && present(&ada) == 0 && present(&cy) == 1);
}

fn go_by(client: &Client, data: &[u8]) -> PictureId {
    let photo = client.node().add_picture(data).unwrap();
    client.set_my_pictures(Pictures { photo: Some(photo), banner: None }).unwrap();
    photo
}

#[test]
fn pictures_reach_friends_even_when_their_owner_is_away() {
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    // Chosen before there is anyone to show it to, and large enough to take many pieces.
    let large: Vec<u8> = (0..700_000u32).flat_map(|n| n.to_le_bytes()).collect();
    let photo = go_by(&ada, &large);
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    wait("Ada's picture to reach Bo", || bo.node().picture(&photo).is_some());
    assert_eq!(bo.node().picture(&photo).unwrap(), large);

    // Messages are not held up by a picture on its way.
    let next = go_by(&ada, &[&large[..], b"!"].concat());
    say(&ada, server, "new picture");
    wait("the message", || texts(&bo, server) == ["new picture"]);
    assert!(bo.node().picture(&next).is_none(), "the message should overtake the picture");
    wait("the new picture", || bo.node().picture(&next).is_some());

    let ada_key = key(&ada);
    drop(ada);
    wait("Bo to notice Ada left", || !bo.is_online(&ada_key));
    let (_c, cy) = person("Cy");
    join(&cy, &bo, server);
    wait("Ada's picture to reach Cy through Bo", || cy.node().picture(&next).is_some());
    assert_eq!(cy.node().server(&server).unwrap().pictures_of(&ada_key).photo, Some(next));
}

#[test]
fn a_soundboard_sound_plays_once_for_everyone_in_the_channel() {
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let (_c, cy) = person("Cy");
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    join(&cy, &ada, server);
    ada.act(server, |node| node.add_asset(server, AssetKind::Sound, "caw", b"a sound")).unwrap();
    let file = ada.node().server(&server).unwrap().assets[0].file;
    wait("the sound to reach the others", || [&bo, &cy].iter().all(|c| c.node().picture(&file).is_some()));
    let lounge = lounge(&ada, server);
    assert!(ada.play_sound(file).is_err(), "not outside a voice channel");
    ada.join_voice(server, lounge, false, false).unwrap();
    bo.join_voice(server, lounge, false, false).unwrap();
    wait("Ada and Bo to meet", || [&ada, &bo].iter().all(|c| c.voice_members(server, lounge).len() == 1));
    let plays = |client: &Client| {
        let updates = client.updates();
        std::iter::from_fn(|| updates.try_recv().ok()).filter(|u| matches!(u, Update::Sound(id) if *id == file)).count()
    };
    ada.play_sound(file).unwrap();
    // Too soon after the first.
    ada.play_sound(file).unwrap();
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!([plays(&ada), plays(&bo), plays(&cy)], [1, 1, 0]);
    assert!(ada.play_sound([1; 32]).is_err(), "only what is on the server");
}

#[test]
fn friends_see_what_someone_is_doing_until_they_leave() {
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    let ada_key = key(&ada);
    ada.set_status(Status { words: format!("tea\n{}", "e".repeat(200)), playing: Some(" ".into()), listening: None });
    wait("Bo to see it", || bo.status_of(&ada_key) != Status::default());
    let seen = bo.status_of(&ada_key);
    assert!(seen.words.starts_with("teaee") && seen.words.chars().count() == 100 && seen.playing.is_none());
    ada.set_status(Status { playing: Some("Chess".into()), ..Default::default() });
    wait("Bo to see the game", || bo.status_of(&ada_key).line().as_deref() == Some("Playing Chess"));
    // Whether they can be reached goes with it.
    assert_eq!(bo.mood_of(&ada_key), Mood::Here);
    ada.set_mood(Mood::Busy);
    assert_eq!(ada.mood_of(&ada_key), Mood::Busy);
    wait("Bo to see that Ada is busy", || bo.mood_of(&ada_key) == Mood::Busy);
    drop(ada);
    wait("it to be gone", || bo.status_of(&ada_key) == Status::default() && bo.mood_of(&ada_key) == Mood::Here);
}

#[test]
fn a_private_message_reaches_someone_through_a_friend() {
    let (_a, ada) = person("Ada");
    let (b, bo) = person("Bo");
    let (_h, hal) = person("Hal");
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    join(&hal, &ada, server);
    let bo_key = key(&bo);
    wait("Hal to know Bo", || hal.node().server(&server).is_some_and(|s| s.members.contains_key(&bo_key)));
    // Bo asks again, and hears from Ada where Hal is. Beyond this computer, people are found by their keys.
    bo.arrange(|_| Ok(())).unwrap();
    wait("Bo and Hal to meet", || bo.is_online(&key(&hal)) && hal.is_online(&bo_key));
    let talk = ada.arrange(|node| node.open_talk(bo_key)).unwrap();
    ada.act(talk, |node| node.post(talk, talk, "hello", None)).unwrap();
    let said = |who: &Client| {
        who.node().server(&talk).map_or_else(Vec::new, |s| s.messages(&talk).iter().map(|m| m.text.clone()).collect())
    };
    wait("Bo to read it", || said(&bo) == ["hello"]);
    wait("Ada to know", || ada.node().delivery(&talk).waiting.is_empty());
    drop(bo);
    wait("Bo to be gone", || !ada.is_online(&bo_key) && !hal.is_online(&bo_key));
    ada.act(talk, |node| node.post(talk, talk, "are you there?", None)).unwrap();
    wait("Hal to hold it", || ada.node().delivery(&talk).holders == 1);
    drop(ada);
    assert!(said(&hal).is_empty() && hal.node().talks().is_empty());
    let bo = open(b.path());
    wait("Bo to get it from Hal", || said(&bo) == ["hello", "are you there?"]);
}

#[test]
fn a_deleted_server_goes_from_everyone_even_from_those_who_were_away() {
    let (_a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let (c, cy) = person("Cy");
    let server = ada.create_server("Friends").unwrap();
    join(&bo, &ada, server);
    join(&cy, &ada, server);
    let cy_key = key(&cy);
    wait("Bo to know Cy", || bo.node().server(&server).is_some_and(|s| s.members.contains_key(&cy_key)));
    // Those who meet know where to find each other later.
    bo.arrange(|_| Ok(())).unwrap();
    wait("Bo and Cy to meet", || bo.is_online(&cy_key) && cy.is_online(&key(&bo)));
    bo.join_voice(server, lounge(&ada, server), false, false).unwrap();
    drop(cy);
    wait("Cy to be gone", || !ada.is_online(&cy_key) && !bo.is_online(&cy_key));
    let invite = ada.invite_code(server).unwrap();
    ada.act(server, |node| node.delete_server(server)).unwrap();
    wait("Bo to hear of it", || bo.node().my_servers().is_empty());
    wait("Bo to be out of voice", || bo.voice().is_none());
    // An invite that was not used in time leads to the same news.
    let (_d, dee) = person("Dee");
    dee.join(&invite).unwrap();
    wait("Dee to hear of it", || dee.node().server(&server).is_some_and(|state| state.deleted.is_some()));
    assert!(dee.node().pending_invites().is_empty() && dee.node().my_servers().is_empty());
    // Cy hears it from Bo, as Ada is away by then.
    drop(ada);
    let cy = open(c.path());
    wait("Cy to hear of it", || cy.node().my_servers().is_empty());
    assert!(cy.node().server(&server).is_some_and(|state| state.deleted.is_some()));
}

#[test]
fn a_short_invite_is_enough_to_join() {
    let (a, ada) = person("Ada");
    let (_b, bo) = person("Bo");
    let server = ada.create_server("Friends").unwrap();
    let short = ada.short_invite(server).recv_blocking().unwrap().unwrap();
    assert!(short.starts_with("Earlybird/") && short.len() == 19, "{short}");
    assert_eq!(ada.short_invite(server).recv_blocking().unwrap().unwrap(), short, "asked twice, the same");
    let error = bo.join("Earlybird/KJEvSVbhk").unwrap_err();
    assert!(error.to_string().contains("no such invite"), "{error:#}");
    // Ada starts again, somewhere else as far as addresses go, and the invite still leads there.
    drop(ada);
    let ada = open(a.path());
    std::thread::sleep(Duration::from_millis(500));
    bo.join(&short).unwrap();
    wait("Bo to join", || bo.node().my_servers().contains(&server));
    wait("Ada to see it", || members(&ada, server) == 2);
    // Someone removed cannot come back with it, and is not given it again.
    let bo_key = key(&bo);
    ada.act(server, |node| node.remove_member(server, bo_key, false, "")).unwrap();
    wait("Bo to be out", || bo.node().my_servers().is_empty());
    let next = ada.short_invite(server).recv_blocking().unwrap().unwrap();
    assert_ne!(next, short);
    bo.join(&next).unwrap();
    wait("Bo to be back", || bo.node().my_servers().contains(&server));
}

#[test]
fn a_friend_code_is_enough_to_become_friends() {
    let (_a, ada) = person("Ada");
    let (b, bo) = person("Bo");
    let (ada_key, bo_key) = (key(&ada), key(&bo));
    let updates = bo.updates();
    let code = bo.friend_code(false).recv_blocking().unwrap().unwrap();
    assert!(code.starts_with("Earlybird/@") && code.len() == 20, "{code}");
    assert_eq!(bo.friend_code(false).recv_blocking().unwrap().unwrap(), code, "asked twice, the same");
    let error = ada.ask_friend("Earlybird/@KJEvSVbhk", "").recv_blocking().unwrap().unwrap_err();
    assert!(error.to_string().contains("nobody has that friend code"), "{error:#}");

    // Bo is away while Ada asks, and comes back somewhere else as far as addresses go.
    drop((bo, updates));
    let asked = ada.ask_friend(&code, "it is me").recv_blocking().unwrap().unwrap();
    assert_eq!(asked, bo_key);
    assert_eq!(ada.node().friend(&bo_key).unwrap().look.name, "Bo");
    let bo = open(b.path());
    let updates = bo.updates();
    // Beyond this computer people are found by their keys. Here, only the code tells where Bo is now.
    std::thread::sleep(Duration::from_millis(500));
    ada.ask_friend(&code, "it is me").recv_blocking().unwrap().unwrap();
    wait("Bo to be asked", || bo.node().friend(&ada_key).is_some());
    wait("Bo to be told", || {
        std::iter::from_fn(|| updates.try_recv().ok()).any(|u| matches!(u, Update::Friend(_, FriendNews::Asked)))
    });
    assert_eq!(bo.node().friend(&ada_key).unwrap().words, "it is me");
    assert!(!ada.node().is_friend(&bo_key));

    bo.befriend(ada_key, |node| node.answer_friend(ada_key, true)).unwrap();
    wait("both to be friends", || ada.node().is_friend(&bo_key) && bo.node().is_friend(&ada_key));
    assert!(ada.node().my_servers().is_empty() && bo.node().my_servers().is_empty());

    // They can write, see what the other does, and see new names and pictures.
    let talk = ada.arrange(|node| node.open_talk(bo_key)).unwrap();
    ada.act(talk, |node| node.post(talk, talk, "hello", None)).unwrap();
    wait("the message", || bo.node().server(&talk).is_some_and(|s| s.messages(&talk).len() == 1));
    ada.set_status(Status { words: "baking".into(), ..Status::default() });
    wait("the status", || bo.status_of(&ada_key).words == "baking");
    let owl = Bird::default().with(Part::Kind, 1);
    ada.set_my_bird(owl).unwrap();
    wait("the bird", || bo.node().bird_of_friend(&ada_key) == Some(owl));
    ada.set_display_name("Ada L").unwrap();
    let photo = go_by(&ada, b"a photo of Ada");
    wait("the new name", || bo.node().friend(&ada_key).unwrap().look.name == "Ada L");
    wait("the photo", || bo.node().picture(&photo).is_some());

    // A new code takes the place of the old one.
    let next = bo.friend_code(true).recv_blocking().unwrap().unwrap();
    assert_ne!(next, code);
    let (_c, cy) = person("Cy");
    let error = cy.ask_friend(&code, "").recv_blocking().unwrap().unwrap_err();
    assert!(error.to_string().contains("no longer in use"), "{error:#}");
    cy.ask_friend(&next, "").recv_blocking().unwrap().unwrap();
    wait("Cy's request", || bo.node().friend(&key(&cy)).is_some_and(|f| f.standing == Standing::Asking));

    ada.befriend(bo_key, |node| node.end_friendship(bo_key)).unwrap();
    wait("Bo to know", || bo.node().friend(&ada_key).is_none());
}

/// A folder with many small files, a large one and an empty folder in it.
fn folder_to_share(at: &Path, large: usize) {
    std::fs::create_dir_all(at.join("many/empty")).unwrap();
    for n in 0..300 {
        std::fs::write(at.join(format!("many/{n}.txt")), format!("file {n}").repeat(n)).unwrap();
    }
    let noise: Vec<u8> = (0..large).map(|n| (n * 31 + n / 257) as u8).collect();
    std::fs::write(at.join("large é.bin"), noise).unwrap();
}

fn share(client: &Client, place: ServerId, path: &Path) -> Shared {
    let what = gather(&[path.to_owned()], Path::new("C:/nowhere"), &mut |_, _| true).unwrap();
    let channel = channel(client, place);
    client.act(place, |node| node.share_files(place, channel, &what)).unwrap();
    what.shared
}

fn same(a: &Path, b: &Path) {
    let names = |at: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(at).unwrap().map(|one| one.unwrap().file_name()).collect();
        names.sort();
        names
    };
    assert_eq!(names(a), names(b));
    for name in names(a) {
        let (a, b) = (a.join(&name), b.join(&name));
        if a.is_dir() {
            same(&a, &b);
        } else {
            assert!(std::fs::read(&a).unwrap() == std::fs::read(&b).unwrap(), "{} differs", b.display());
            let changed = |at: &Path| std::fs::metadata(at).unwrap().modified().unwrap();
            assert!(changed(&a).duration_since(changed(&b)).unwrap_or_default() < Duration::from_millis(2));
        }
    }
}

fn state(client: &Client, what: &Shared) -> Option<DownloadState> {
    client.download_of(&what.id).map(|now| now.download.state)
}

#[test]
fn a_shared_folder_arrives_whole_even_when_interrupted() {
    let ((_a, ada), (b, bo), files) = (person("Ada"), person("Bo"), tempfile::tempdir().unwrap());
    let server = friends(&[&ada, &bo]);
    let (trip, downloads) = (files.path().join("Trip"), files.path().join("Downloads"));
    std::fs::create_dir(&downloads).unwrap();
    folder_to_share(&trip, 60_000_000);
    let what = share(&ada, server, &trip);
    wait("the card to arrive", || texts(&bo, server).contains(&what.to_string()));
    bo.download(key(&ada), what.clone(), &downloads).unwrap();
    // Stopped on the way, then again by closing Earlybird.
    let some = |bo: &Client, least: u64| bo.download_of(&what.id).is_some_and(|now| now.done > least);
    wait("some of it", || some(&bo, 5_000_000));
    bo.pause_download(&what.id).unwrap();
    assert_eq!(state(&bo, &what), Some(DownloadState::Paused));
    std::thread::sleep(Duration::from_millis(300));
    let paused = bo.download_of(&what.id).unwrap();
    assert!(!paused.running && paused.done < what.bytes, "{} of {}", paused.done, what.bytes);
    bo.resume_download(&what.id).unwrap();
    wait("more of it", || some(&bo, paused.done) || state(&bo, &what) == Some(DownloadState::Done));
    drop(bo);
    let bo = open(b.path());
    wait("all of it", || state(&bo, &what) == Some(DownloadState::Done));
    let now = bo.download_of(&what.id).unwrap();
    assert_eq!((now.done, now.download.missed.len()), (what.bytes, 0));
    same(&trip, &now.download.into);
    // Windows knows it came from someone else.
    let mark = std::fs::read_to_string(now.download.into.join("many/7.txt:Zone.Identifier")).unwrap();
    assert!(mark.contains("ZoneId=3"));
    wait("Ada to be done", || ada.fetching_from_us(&what.id).is_empty());
    // Fetched again, it goes beside the first.
    bo.download(key(&ada), what.clone(), &downloads).unwrap();
    assert_eq!(bo.download_of(&what.id).unwrap().download.into, downloads.join("Trip (2)"));
}

#[test]
fn what_changed_or_is_no_longer_shared_does_not_arrive() {
    let ((_a, ada), (_b, bo), (_h, hal)) = (person("Ada"), person("Bo"), person("Hal"));
    let (files, server) = (tempfile::tempdir().unwrap(), friends(&[&ada, &bo, &hal]));
    let (trip, downloads) = (files.path().join("Trip"), files.path().join("Downloads"));
    std::fs::create_dir(&downloads).unwrap();
    folder_to_share(&trip, 1000);
    // In a conversation, only its people get it.
    let (ada_key, bo_key) = (key(&ada), key(&bo));
    let talk = ada.arrange(|node| node.open_talk(bo_key)).unwrap();
    let what = share(&ada, talk, &trip);
    std::fs::write(trip.join("many/5.txt"), "something else").unwrap();
    wait("the card to arrive", || texts(&bo, talk).contains(&what.to_string()));
    hal.download(ada_key, what.clone(), &downloads).unwrap();
    wait("Hal to be refused", || matches!(state(&hal, &what), Some(DownloadState::Failed(_))));
    bo.download(ada_key, what.clone(), &downloads).unwrap();
    wait("the rest", || state(&bo, &what) == Some(DownloadState::Done));
    let now = bo.download_of(&what.id).unwrap();
    assert_eq!(now.download.missed, ["many/5.txt"]);
    assert!(!now.download.into.join("many/5.txt").exists() && now.download.into.join("many/6.txt").exists());

    // A card is only good while its message stands.
    let one = share(&ada, server, &trip.join("large é.bin"));
    let general = channel(&ada, server);
    let posted = ada.node().server(&server).unwrap().messages(&general).last().unwrap().id;
    bo.download(ada_key, one.clone(), &downloads).unwrap();
    wait("the file", || state(&bo, &one) == Some(DownloadState::Done));
    assert_eq!(std::fs::read(downloads.join("large é.bin")).unwrap().len(), 1000);
    ada.act(server, |node| node.delete(server, posted)).unwrap();
    assert!(ada.node().my_share(&one.id).is_none());
    hal.download(ada_key, one.clone(), &downloads).unwrap();
    wait("Hal to be refused", || matches!(state(&hal, &one), Some(DownloadState::Failed(_))));
    let left = downloads.join("large é (2).bin.earlybird-part");
    assert!(left.exists());
    hal.forget_download(&one.id).unwrap();
    wait("nothing to be left", || !left.exists());
}

const GB: u64 = 1_000_000_000;
/// The end of a huge file that is not empty.
const END: u64 = 50_000_000;

/// Lets what is empty in a file take no room.
fn allow_holes(at: &Path) {
    let done = std::process::Command::new("fsutil").args(["sparse", "setflag"]).arg(at).output().unwrap();
    assert!(done.status.success(), "{done:?}");
}

/// A file of this size that takes hardly any room. Each gigabyte starts with its number, and its end is not empty.
fn huge(at: &Path, bytes: u64) {
    let mut file = std::fs::File::create(at).unwrap();
    allow_holes(at);
    file.set_len(bytes).unwrap();
    for n in 1..bytes / GB {
        file.seek(SeekFrom::Start(n * GB)).unwrap();
        file.write_all(&n.to_le_bytes()).unwrap();
    }
    file.seek(SeekFrom::Start(bytes - END)).unwrap();
    file.write_all(&(0..END).map(|n| (n * 31 + n / 257) as u8).collect::<Vec<_>>()).unwrap();
}

fn read_at(path: &Path, at: u64, bytes: usize) -> Vec<u8> {
    let (mut file, mut data) = (std::fs::File::open(path).unwrap(), vec![0; bytes]);
    file.seek(SeekFrom::Start(at)).unwrap();
    file.read_exact(&mut data).unwrap();
    data
}

/// Prints how fast a large file goes, and sees that all of it is where it belongs. Run with
/// `--release -- --ignored --nocapture speed`.
#[test]
#[ignore = "a measurement"]
fn speed_of_a_large_file() {
    let ((_a, ada), (_b, bo), files) = (person("Ada"), person("Bo"), tempfile::tempdir().unwrap());
    let server = friends(&[&ada, &bo]);
    let from = files.path().join("large.bin");
    // More than fits in 32 bits.
    huge(&from, 6 * GB);
    let what = share(&ada, server, &from);
    let start = std::time::Instant::now();
    bo.download(key(&ada), what.clone(), files.path()).unwrap();
    while state(&bo, &what) != Some(DownloadState::Done) {
        assert!(start.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("{:.0} MB/s", 6000.0 / start.elapsed().as_secs_f64());
    let into = bo.download_of(&what.id).unwrap().download.into;
    for n in 1..6 {
        assert_eq!(read_at(&into, n * GB, 8), n.to_le_bytes());
    }
    assert!(read_at(&into, 6 * GB - END, END as usize) == read_at(&from, 6 * GB - END, END as usize));
}

#[test]
#[ignore = "needs 50 GB of room on the disk, though it hardly uses it"]
fn a_file_of_50_gb_goes_on_where_it_stopped() {
    let ((_a, ada), (_b, bo), files) = (person("Ada"), person("Bo"), tempfile::tempdir().unwrap());
    let server = friends(&[&ada, &bo]);
    let (from, downloads) = (files.path().join("huge.bin"), files.path().join("Downloads"));
    std::fs::create_dir(&downloads).unwrap();
    huge(&from, 50 * GB);
    let start = std::time::Instant::now();
    let what = share(&ada, server, &from);
    println!("50 GB shared in {:.1?}", start.elapsed());
    bo.download(key(&ada), what.clone(), &downloads).unwrap();
    wait("the start of it", || bo.download_of(&what.id).is_some_and(|now| now.done > 0));
    bo.pause_download(&what.id).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    // As if all but half of its end had arrived.
    let part = downloads.join("huge.bin.earlybird-part");
    allow_holes(&part);
    std::fs::OpenOptions::new().write(true).open(&part).unwrap().set_len(50 * GB - END / 2).unwrap();
    let start = std::time::Instant::now();
    bo.resume_download(&what.id).unwrap();
    wait("the rest of it", || state(&bo, &what) == Some(DownloadState::Done));
    println!("the last {} MB arrived in {:.1?}", END / 2_000_000, start.elapsed());
    let into = downloads.join("huge.bin");
    assert_eq!(std::fs::metadata(&into).unwrap().len(), 50 * GB);
    assert_eq!(bo.download_of(&what.id).unwrap().done, 50 * GB);
    let half = (END / 2) as usize;
    assert!(read_at(&into, 50 * GB - END / 2, half) == read_at(&from, 50 * GB - END / 2, half));
}

/// Their PC died, and nobody has noticed yet: it looks as if they never left.
#[test]
fn someone_whose_pc_died_is_let_back_in_at_once() {
    // Of two connections, the one made by whoever has the smaller key was kept, so that has to be Bo.
    let ((_a, ada), (_b, bo)) = loop {
        let (ada, bo) = (person("Ada"), person("Bo"));
        if key(&bo.1) < key(&ada.1) {
            break (ada, bo);
        }
    };
    let server = friends(&[&ada, &bo]);
    let dir = TempDir::new().unwrap();
    let mut again = open(dir.path());
    // The old copy says nothing from here on, not even goodbye.
    again.restore(&ada.node().backup()).unwrap();
    std::thread::sleep(Duration::from_millis(3500));
    again.join(&bo.invite_code(server).unwrap()).unwrap();
    wait("Ada to be back", || members(&again, server) == 2);
}

#[test]
fn a_server_brought_back_from_a_file_catches_up_at_once() {
    let ((_a, ada), (_b, bo)) = (person("Ada"), person("Bo"));
    let server = friends(&[&ada, &bo]);
    let file = ada.node().save_server(&server).unwrap();
    let backup = ada.node().backup();
    say(&ada, server, "after the file was made");
    wait("Bo to have it", || texts(&bo, server).len() == 1);
    drop(ada);

    let dir = TempDir::new().unwrap();
    let mut ada = open(dir.path());
    ada.restore(&backup).unwrap();
    ada.arrange(|node| node.bring_back(Archive::read(&file).unwrap())).unwrap();
    ada.join(&bo.invite_code(server).unwrap()).unwrap();
    wait("Ada to have what she said since", || texts(&ada, server).len() == 1);
    assert!(!ada.node().is_catching_up(&server), "there is nothing more to wait for");
    say(&ada, server, "back again");
    wait("Bo to hear from her", || texts(&bo, server) == ["after the file was made", "back again"]);
}

#[test]
fn people_hear_who_has_read_what_they_wrote() {
    let (_a, ada) = person("Ada");
    let (b, bo) = person("Bo");
    let (_c, cy) = person("Cy");
    let server = friends(&[&ada, &bo, &cy]);
    let general = channel(&ada, server);
    say(&ada, server, "for all of you");
    wait("it to arrive", || texts(&bo, server).len() == 1 && texts(&cy, server).len() == 1);
    let said = ada.node().server(&server).unwrap().messages(&general)[0].id;
    let seen =
        |client: &Client| client.node().seen_by(&server, &said).into_iter().map(|(who, _)| who).collect::<Vec<_>>();
    bo.note_read(server, general, 0).unwrap();
    wait("Ada to hear that Bo has read it", || seen(&ada) == [key(&bo)]);
    assert!(seen(&cy).is_empty(), "that is not for Cy");
    cy.note_read(server, general, 0).unwrap();
    wait("Ada to hear of Cy as well", || seen(&ada) == [key(&bo), key(&cy)]);
    wait("Bo to know that she heard", || bo.node().reads_for(&key(&ada)).is_empty());

    // Privately, and read while the other is away.
    let talk = bo.arrange(|node| node.open_talk(key(&ada))).unwrap();
    bo.act(talk, |node| node.post(talk, talk, "just for you", None)).unwrap();
    wait("the private message", || ada.node().server(&talk).is_some_and(|s| s.messages(&talk).len() == 1));
    let private = ada.node().server(&talk).unwrap().messages(&talk)[0].id;
    let bo_key = key(&bo);
    drop(bo);
    wait("Ada to notice that Bo left", || !ada.is_online(&bo_key));
    let before = now_ms();
    ada.note_read(talk, talk, 0).unwrap();
    let after = now_ms();
    let bo = open(b.path());
    wait("Bo to hear of it once back", || !bo.node().seen_by(&talk, &private).is_empty());
    let (who, at) = bo.node().seen_by(&talk, &private)[0];
    assert!(who == key(&ada) && (before..=after).contains(&at), "it says when it was read, not when they met");
}
