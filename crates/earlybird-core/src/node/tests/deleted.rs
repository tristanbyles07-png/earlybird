//! Servers that an owner deletes.

use super::*;
use crate::CheckedLoad;

/// What `who` hears of the end of a server from `from`.
fn hear(from: &Node, who: &mut Node, server: ServerId) {
    let invite = who.pending_invite(&server).cloned();
    let events = from.end_of(&server, &who.me(), invite.as_ref(), &who.vector(&server)).unwrap();
    who.ingest(server, Checked::all(events), invite.is_some()).unwrap();
}

/// How much of what was said on a server is still kept.
fn said(node: &Node, server: ServerId) -> usize {
    let kept = node.store.events().unwrap().into_iter().filter(|(on, _)| *on == server);
    kept.filter(|(_, event)| event.decode().unwrap().action.is_talk()).count()
}

#[test]
fn only_an_owner_deletes_a_server() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    assert!(bo.delete_server(server).is_err());
    ada.set_admin(server, bo.me(), true).unwrap();
    sync(&ada, &mut bo, server);
    assert!(bo.delete_server(server).is_err());
    // Nor does it help to say so without asking one's own copy.
    let (seq, ts) = (bo.servers[&server].last_number(&bo.me()) + 1, now_ms() + 5);
    let body = Body { server: Some(server), author: bo.me(), seq, ts, action: Action::DeleteServer };
    let forged = SignedEvent::sign(&body, &bo.secret_key()).unwrap();
    ada.ingest(server, Checked::all(vec![forged]), false).unwrap();
    assert_eq!(ada.my_servers(), [server]);

    ada.set_owner(server, bo.me(), true).unwrap();
    sync(&ada, &mut bo, server);
    bo.delete_server(server).unwrap();
    hear(&bo, &mut ada, server);
    assert!(ada.my_servers().is_empty() && bo.my_servers().is_empty());
}

#[test]
fn a_deleted_server_ends_for_everyone_and_what_was_said_goes() {
    let (a, mut ada, b, mut bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut cy, server);
    both(&mut ada, &mut bo, server);
    let channel = general(&ada, server);
    let one = ada.post(server, channel, "one", None).unwrap().id();
    ada.open_thread(server, one, "aside").unwrap();
    ada.add_asset(server, AssetKind::Emoji, "wave", b"a wave").unwrap();
    sync(&ada, &mut bo, server);
    bo.post(server, channel, "two", None).unwrap();
    assert_eq!((said(&ada, server), said(&bo, server)), (2, 3));

    let saved = ada.save_server(&server).unwrap();
    ada.delete_server(server).unwrap();
    let left = ada.server(&server).unwrap();
    assert_eq!((left.name.as_str(), left.members.len(), left.channels.len()), ("Friends", 0, 0));
    assert_eq!(left.deleted.as_ref().unwrap().people.len(), 3);
    assert!(ada.my_servers().is_empty() && ada.post(server, channel, "still here?", None).is_err());
    let error = ada.bring_back(Archive::read(&saved).unwrap()).unwrap_err();
    assert!(error.to_string().contains("deleted"), "{error:#}");
    assert!(ada.invite(server, DAY).is_err() && ada.save_server(&server).is_err());
    assert_eq!(said(&ada, server), 0);
    // Nobody gets anything from her any more but that.
    assert!(!ada.may_sync(&server, &bo.me(), None));

    // Bo hears it from Ada, and Cy, who has not heard the last of it, from Bo.
    hear(&ada, &mut bo, server);
    assert!(bo.my_servers().is_empty());
    assert_eq!(said(&bo, server), 1, "his last word, so that his numbers go on from there");
    let deleted = bo.server(&server).unwrap().deleted.clone().unwrap();
    assert_eq!((deleted.by, bo.server(&server).unwrap().name_of(&ada.me())), (ada.me(), "Ada".to_owned()));
    hear(&bo, &mut cy, server);
    assert!(cy.my_servers().is_empty() && cy.server(&server).unwrap().deleted.is_some());
    let (_d, dee) = person("Dee");
    assert!(ada.end_of(&server, &dee.me(), None, &Default::default()).is_none(), "it is nothing to strangers");

    drop((ada, bo));
    let (ada, bo) = (Node::open(a.path()).unwrap(), Node::open(b.path()).unwrap());
    assert!(ada.my_servers().is_empty() && bo.my_servers().is_empty());
    assert!(ada.picture(&picture_id(b"a wave")).is_none(), "nobody uses it any more");
}

#[test]
fn an_invite_to_a_deleted_server_leads_nowhere() {
    let (_a, mut ada, _b, _bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    ada.delete_server(server).unwrap();
    hear(&ada, &mut cy, server);
    assert!(cy.pending_invites().is_empty() && cy.my_servers().is_empty());
}

#[test]
fn a_deleted_server_is_heard_of_through_the_mailbox() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    both(&mut ada, &mut bo, server);
    ada.post(server, general(&ada, server), "a last word", None).unwrap();
    ada.delete_server(server).unwrap();
    let left = ada.pack(ada.lacking(now_ms()));
    assert!(!left.is_empty() && left.iter().all(|one| one.to == [bo.me()]));
    for one in left {
        let load = CheckedLoad::new(one.load, bo.me());
        bo.take_load(ada.me(), load).unwrap();
    }
    assert!(bo.my_servers().is_empty());
}

#[test]
fn whoever_was_no_owner_any_more_ends_nothing_for_those_who_know() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut cy, server);
    ada.set_owner(server, bo.me(), true).unwrap();
    let channel = general(&ada, server);
    ada.post(server, channel, "hello", None).unwrap();
    both(&mut ada, &mut bo, server);
    sync(&ada, &mut cy, server);
    cy.post(server, channel, "hi", None).unwrap();
    sync(&cy, &mut ada, server);

    // Ada changes her mind while Bo is away.
    ada.set_owner(server, bo.me(), false).unwrap();
    bo.delete_server(server).unwrap();
    hear(&bo, &mut cy, server);
    assert!(cy.my_servers().is_empty());
    ada.ingest(server, Checked::all(bo.missing_for(&server, &ada.vector(&server))), false).unwrap();
    assert_eq!(ada.my_servers(), [server]);

    // With a new invite Cy has all of it back.
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut cy, server);
    assert_eq!(cy.my_servers(), [server]);
    assert_eq!(texts(&cy, server), ["hello", "hi"]);
    cy.post(server, channel, "back again", None).unwrap();
    sync(&cy, &mut ada, server);
    assert_eq!(texts(&ada, server), ["hello", "hi", "back again"]);
}

#[test]
fn it_does_not_matter_when_one_hears_of_the_end() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    both(&mut ada, &mut bo, server);
    let channel = general(&ada, server);
    bo.post(server, channel, "before", None).unwrap();
    let end = ada.delete_server(server).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(3));
    bo.post(server, channel, "after", None).unwrap();
    // Here it comes before what is there already.
    bo.ingest(server, Checked::all(vec![end]), false).unwrap();
    assert!(bo.my_servers().is_empty());
    ada.ingest(server, Checked::all(bo.missing_for(&server, &Default::default())), false).unwrap();
    assert_eq!(ada.server(&server), bo.server(&server));
}

#[test]
fn the_private_channels_of_a_deleted_server_go_with_it() {
    let (a, mut ada, b, mut bo, server) = two_members();
    let crew = ada.set_role(server, None, role("crew", &[])).unwrap().id();
    ada.give_role(server, crew, bo.me(), None).unwrap();
    sync(&ada, &mut bo, server);
    let channel = ada.start_channel(server, "crew-only", vec![crew]).unwrap();
    ada.post(channel, channel, "only for the crew", None).unwrap();
    // A group is its people's own, and stays with them.
    let group = ada.start_group("Trip", &[bo.me()], Some(server)).unwrap();
    hand_over(&mut ada, &mut bo, &[]);
    assert_eq!(bo.talks().len(), 2);

    ada.delete_server(server).unwrap();
    assert!(ada.talks() == [group] && ada.talk(&channel).is_none());
    // Bo, who has not heard of it, still says something there.
    bo.post(channel, channel, "anyone?", None).unwrap();
    hand_over(&mut bo, &mut ada, &[]);
    assert_eq!(ada.talks(), [group]);
    hear(&ada, &mut bo, server);
    assert!(bo.talks() == [group] && bo.talk(&channel).is_none());

    drop((ada, bo));
    for (dir, was) in [(a, "Ada"), (b, "Bo")] {
        let node = Node::open(dir.path()).unwrap();
        assert!(node.talks() == [group] && node.talk(&channel).is_none(), "for {was}");
        assert_eq!(node.store.talk_events().unwrap().len(), 2, "the group's own");
    }
}
