use super::*;
use crate::ChannelKind;
use tempfile::TempDir;

const DAY: u64 = 24 * 60 * 60 * 1000;

fn person(name: &str) -> (TempDir, Node) {
    let dir = TempDir::new().unwrap();
    let mut node = Node::open(dir.path()).unwrap();
    node.set_display_name(name).unwrap();
    (dir, node)
}

/// What a connection does: send what the other side lacks.
fn sync(from: &Node, to: &mut Node, server: ServerId) {
    let missing = from.missing_for(&server, &to.vector(&server));
    to.ingest(server, missing).unwrap();
}

fn both(a: &mut Node, b: &mut Node, server: ServerId) {
    sync(a, b, server);
    sync(b, a, server);
}

fn general(node: &Node, server: ServerId) -> EventId {
    node.server(&server).unwrap().channels[0].id
}

fn texts(node: &Node, server: ServerId) -> Vec<String> {
    let state = node.server(&server).unwrap();
    state.messages(&general(node, server)).iter().map(|m| m.text.clone()).collect()
}

/// Ada owns a server and Bo has joined it by invite.
fn two_members() -> (TempDir, Node, TempDir, Node, ServerId) {
    let (ad, mut ada) = person("Ada");
    let (bd, mut bo) = person("Bo");
    let (server, _) = ada.create_server("Friends").unwrap();
    bo.join(ada.invite(server, DAY).unwrap()).unwrap();
    assert!(ada.may_sync(&server, &bo.me(), bo.pending_invites().first()));
    both(&mut ada, &mut bo, server);
    (ad, ada, bd, bo, server)
}

#[test]
fn a_server_survives_a_restart() {
    let (dir, mut ada) = person("Ada");
    let (server, _) = ada.create_server("Friends").unwrap();
    let channel = general(&ada, server);
    ada.post(server, channel, "hello", None).unwrap();
    let me = ada.me();
    drop(ada);
    let ada = Node::open(dir.path()).unwrap();
    assert_eq!(ada.me(), me);
    assert_eq!(ada.my_servers(), vec![server]);
    assert_eq!(texts(&ada, server), ["hello"]);
}

#[test]
fn an_invited_friend_joins_and_both_copies_match() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    assert!(bo.pending_invites().is_empty());
    let channel = general(&ada, server);
    ada.post(server, channel, "one", None).unwrap();
    bo.post(server, channel, "two", None).unwrap();
    both(&mut ada, &mut bo, server);
    assert_eq!(ada.server(&server), bo.server(&server));
    assert_eq!(ada.server(&server).unwrap().members.len(), 2);
    assert_eq!(texts(&bo, server).len(), 2);
}

#[test]
fn replies_edits_reactions_and_deletes() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let first = ada.post(server, channel, "helo", None).unwrap().id();
    ada.edit(server, first, "hello").unwrap();
    both(&mut ada, &mut bo, server);
    assert!(bo.edit(server, first, "hijack").is_err());
    assert!(bo.delete(server, first).is_err());
    let reply = bo.post(server, channel, "hi", Some(first)).unwrap().id();
    bo.toggle_reaction(server, first, "👍").unwrap();
    both(&mut ada, &mut bo, server);
    let message = ada.server(&server).unwrap().message(&first).unwrap().clone();
    assert_eq!((message.text.as_str(), message.edited, message.reactions["👍"].len()), ("hello", true, 1));
    assert_eq!(ada.server(&server).unwrap().message(&reply).unwrap().reply_to, Some(first));
    bo.toggle_reaction(server, first, "👍").unwrap();
    ada.delete(server, reply).unwrap();
    both(&mut ada, &mut bo, server);
    assert!(bo.server(&server).unwrap().message(&first).unwrap().reactions.is_empty());
    assert_eq!(texts(&bo, server), ["hello"]);
}

#[test]
fn voice_channels_hold_people_not_messages() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let state = bo.server(&server).unwrap();
    let channels: Vec<_> = state.channels.iter().map(|c| (c.name.as_str(), c.kind)).collect();
    assert_eq!(channels, [("general", ChannelKind::Text), ("Lounge", ChannelKind::Voice)]);
    let lounge = state.channels[1].id;
    assert!(ada.post(server, lounge, "hello?", None).is_err());
    assert!(bo.create_voice_channel(server, "Games").is_err(), "members cannot add channels");
    // A text and a voice channel may share a name; two of a kind may not.
    ada.create_voice_channel(server, "general").unwrap();
    assert!(ada.create_voice_channel(server, " lounge ").is_err());
    both(&mut ada, &mut bo, server);
    assert_eq!(ada.server(&server), bo.server(&server));
}

#[test]
fn only_admins_add_channels() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    assert!(bo.create_channel(server, "games").is_err());
    ada.set_admin(server, bo.me(), true).unwrap();
    both(&mut ada, &mut bo, server);
    bo.create_channel(server, "games").unwrap();
    assert!(bo.set_admin(server, ada.me(), false).is_err());
    assert!(bo.remove_member(server, ada.me(), true).is_err());
}

#[test]
fn strangers_and_forged_invites_get_nothing() {
    let (_a, ada, _b, bo, server) = two_members();
    let (_s, stranger) = person("Sly");
    assert!(!ada.may_sync(&server, &stranger.me(), None));
    let mut invite = bo.invite(server, DAY).unwrap();
    assert!(ada.may_sync(&server, &stranger.me(), Some(&invite)));
    invite.expires_ms += 1;
    assert!(!ada.may_sync(&server, &stranger.me(), Some(&invite)));
    let expired = bo.invite(server, 0).unwrap();
    assert!(!ada.may_sync(&server, &stranger.me(), Some(&expired)));
    assert!(stranger.invite(server, DAY).is_err());
}

#[test]
fn a_banned_member_cannot_post_even_backdated() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    bo.post(server, channel, "before", None).unwrap();
    both(&mut ada, &mut bo, server);
    let old_invite = ada.invite(server, DAY).unwrap();
    // Bo writes while offline, then Ada bans Bo without having seen it.
    let sneaky = bo.post(server, channel, "after", None).unwrap();
    ada.remove_member(server, bo.me(), true).unwrap();
    ada.ingest(server, vec![sneaky]).unwrap();
    assert_eq!(texts(&ada, server), ["before"]);
    assert!(!ada.may_sync(&server, &bo.me(), Some(&old_invite)));
    sync(&ada, &mut bo, server);
    assert!(bo.my_servers().is_empty());
}

#[test]
fn a_kicked_member_can_be_invited_back() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    ada.remove_member(server, bo.me(), false).unwrap();
    sync(&ada, &mut bo, server);
    assert!(bo.my_servers().is_empty());
    bo.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut bo, server);
    let channel = general(&ada, server);
    bo.post(server, channel, "back", None).unwrap();
    both(&mut ada, &mut bo, server);
    assert_eq!(texts(&ada, server), ["back"]);
}

#[test]
fn a_kick_cancels_invites_made_before_it() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let old = ada.invite(server, DAY).unwrap();
    ada.remove_member(server, bo.me(), false).unwrap();
    assert!(!ada.may_sync(&server, &bo.me(), Some(&old)));
    let history = ada.removal_history(&server, &bo.me(), &bo.vector(&server)).unwrap();
    bo.ingest(server, history).unwrap();
    assert!(bo.my_servers().is_empty());
    bo.join(old).unwrap();
    bo.ingest(server, Vec::new()).unwrap();
    assert!(bo.my_servers().is_empty() && bo.pending_invites().is_empty());
}

#[test]
fn a_second_copy_cannot_open_the_same_folder() {
    let (dir, _ada) = person("Ada");
    assert!(Node::open(dir.path()).is_err());
}

#[test]
fn applying_on_top_matches_a_full_replay() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let id = bo.post(server, channel, "x", None).unwrap().id();
    both(&mut ada, &mut bo, server);
    ada.toggle_reaction(server, id, "👀").unwrap();
    ada.create_channel(server, "games").unwrap();
    ada.delete(server, id).unwrap();
    both(&mut ada, &mut bo, server);
    for node in [&mut ada, &mut bo] {
        let kept = node.server(&server).unwrap().clone();
        node.servers.get_mut(&server).unwrap().rebuild(server);
        assert_eq!(node.server(&server), Some(&kept));
    }
}

#[test]
fn tampered_events_are_refused() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let mut event = ada.post(server, channel, "pay Bo 1", None).unwrap();
    let last = event.bytes.len() - 2;
    event.bytes[last] ^= 1;
    assert!(event.verify().is_err());
    assert!(bo.ingest(server, vec![event]).unwrap().new.is_empty());
}

#[test]
fn arrival_order_does_not_matter() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    for n in 0..5 {
        let id = ada.post(server, channel, &format!("a{n}"), None).unwrap().id();
        sync(&ada, &mut bo, server);
        bo.toggle_reaction(server, id, "🔥").unwrap();
        sync(&bo, &mut ada, server);
    }
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    let mut backwards = ada.missing_for(&server, &VersionVector::new());
    backwards.reverse();
    for event in backwards {
        cy.ingest(server, vec![event]).unwrap();
    }
    both(&mut ada, &mut cy, server);
    both(&mut ada, &mut bo, server);
    assert_eq!(ada.server(&server), cy.server(&server));
    assert_eq!(ada.server(&server), bo.server(&server));
}
