//! Copies of Earlybird for people who do not exist, connected on this computer only.
#![allow(dead_code)] // Each set of tests uses some of it.

use std::path::Path;
use std::time::{Duration, Instant};

use earlybird_core::{ChannelKind, EventId, Key, ServerId};
use earlybird_net::{Client, Reach};
use tempfile::TempDir;

pub fn open(dir: &Path) -> Client {
    Client::start(dir, Reach::ThisComputer).unwrap()
}

pub fn person(name: &str) -> (TempDir, Client) {
    let dir = TempDir::new().unwrap();
    let client = open(dir.path());
    client.set_display_name(name).unwrap();
    (dir, client)
}

pub fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn members(client: &Client, server: ServerId) -> usize {
    client.node().server(&server).map_or(0, |s| s.members.len())
}

pub fn texts(client: &Client, server: ServerId) -> Vec<String> {
    let node = client.node();
    let Some(state) = node.server(&server) else { return Vec::new() };
    let Some(general) = state.channels.first() else { return Vec::new() };
    state.messages(&general.id).iter().map(|m| m.text.clone()).collect()
}

pub fn say(client: &Client, server: ServerId, text: &str) {
    let channel = client.node().server(&server).unwrap().channels[0].id;
    client.act(server, |node| node.post(server, channel, text, None)).unwrap();
}

pub fn key(client: &Client) -> Key {
    client.node().me()
}

pub fn join(client: &Client, inviter: &Client, server: ServerId) {
    client.join(&inviter.invite_code(server).unwrap()).unwrap();
    wait("the join to finish", || client.node().my_servers().contains(&server));
    wait("the inviter to see the join", || inviter.node().server(&server).unwrap().members.contains_key(&key(client)));
}

/// A server the first of them made and the others joined.
pub fn friends(people: &[&Client]) -> ServerId {
    let server = people[0].create_server("Friends").unwrap();
    people[1..].iter().for_each(|client| join(client, people[0], server));
    wait("everyone to see everyone", || people.iter().all(|client| members(client, server) == people.len()));
    server
}

pub fn channel(client: &Client, server: ServerId) -> EventId {
    client.node().server(&server).unwrap().channels[0].id
}

/// The voice channel every new server has.
pub fn lounge(client: &Client, server: ServerId) -> EventId {
    client.node().server(&server).unwrap().channels_of(ChannelKind::Voice).next().unwrap().id
}
