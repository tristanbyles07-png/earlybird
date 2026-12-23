//! Real connections between copies on this computer. Nothing leaves it.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use earlybird_core::{ChannelKind, Key, ServerId, VideoFrame};
use earlybird_net::{Client, Reach};
use tempfile::TempDir;

fn open(dir: &Path) -> Client {
    Client::start(dir, Reach::ThisComputer).unwrap()
}

fn person(name: &str) -> (TempDir, Client) {
    let dir = TempDir::new().unwrap();
    let client = open(dir.path());
    client.set_display_name(name).unwrap();
    (dir, client)
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn members(client: &Client, server: ServerId) -> usize {
    client.node().server(&server).map_or(0, |s| s.members.len())
}

fn texts(client: &Client, server: ServerId) -> Vec<String> {
    let node = client.node();
    let Some(state) = node.server(&server) else { return Vec::new() };
    let Some(general) = state.channels.first() else { return Vec::new() };
    state.messages(&general.id).iter().map(|m| m.text.clone()).collect()
}

fn say(client: &Client, server: ServerId, text: &str) {
    let channel = client.node().server(&server).unwrap().channels[0].id;
    client.act(server, |node| node.post(server, channel, text, None)).unwrap();
}

fn key(client: &Client) -> Key {
    client.node().me()
}

fn join(client: &Client, inviter: &Client, server: ServerId) {
    client.join(&inviter.invite_code(server).unwrap()).unwrap();
    wait("the join to finish", || client.node().my_servers().contains(&server));
    wait("the inviter to see the join", || inviter.node().server(&server).unwrap().members.contains_key(&key(client)));
}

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

/// The point of everyone keeping a copy: the author need not be there.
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
    ada.act(server, |node| node.remove_member(server, bo_key, true)).unwrap();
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
    let lounge = ada.node().server(&server).unwrap().channels_of(ChannelKind::Voice).next().unwrap().id;
    ada.join_voice(server, lounge, false, false).unwrap();
    bo.join_voice(server, lounge, false, false).unwrap();
    wait("Ada and Bo to meet", || ada.voice_members(server, lounge).len() == 1);

    let (pictures, queued) = async_channel::bounded(16);
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    ada.start_sharing(queued, move || {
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
    let lounge = ada.node().server(&server).unwrap().channels_of(ChannelKind::Voice).next().unwrap().id;
    let present = |client: &Client| client.voice_members(server, lounge).len();

    ada.join_voice(server, lounge, false, false).unwrap();
    bo.join_voice(server, lounge, false, false).unwrap();
    wait("Ada and Bo to meet", || present(&ada) == 1 && present(&bo) == 1);
    // Cy is not in the channel but can see who is.
    wait("Cy to see both", || present(&cy) == 2);

    let (at_bo, at_cy, said) = (bo.voice_heard(), cy.voice_heard(), ada.voice_said());
    wait("audio to arrive", || {
        let _ = said.try_send((1, vec![9; 80]));
        !at_bo.is_empty()
    });
    assert_eq!(at_bo.try_recv().unwrap(), (key(&ada), 1, vec![9; 80]));
    assert!(at_cy.is_empty(), "only those in the channel hear");

    bo.set_voice_flags(true, false);
    wait("Ada to see Bo muted", || ada.voice_members(server, lounge).iter().any(|m| m.muted));

    bo.leave_voice();
    wait("Ada to see Bo gone", || present(&ada) == 0);
    while at_bo.try_recv().is_ok() {}
    said.try_send((2, vec![9; 80])).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(at_bo.is_empty(), "nothing is sent to someone who left");

    bo.join_voice(server, lounge, false, false).unwrap();
    wait("Bo to be back", || present(&ada) == 1);
    let removed = key(&bo);
    ada.act(server, |node| node.remove_member(server, removed, false)).unwrap();
    wait("Bo to be put out", || bo.voice().is_none() && present(&ada) == 0 && present(&cy) == 1);
}
