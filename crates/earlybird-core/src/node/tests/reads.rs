//! Who has read what.

use super::*;
use crate::MAX_READS;

/// `reader` tells `author` what they have read, and hears that it arrived. Returns how many messages that was.
fn tell(reader: &Node, author: &Node) -> usize {
    let mut told = 0;
    for (place, reads) in reader.reads_for(&author.me()) {
        told += reads.len();
        let (heard, _) = author.take_reads(reader.me(), place, reads).unwrap();
        reader.reads_heard(&author.me(), &heard).unwrap();
    }
    told
}

fn readers(node: &Node, place: ServerId, message: EventId) -> Vec<Key> {
    node.seen_by(&place, &message).into_iter().map(|(who, _)| who).collect()
}

#[test]
fn only_whoever_wrote_it_hears_that_it_was_read_and_when() {
    let (a_dir, mut ada, b_dir, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let start = now_ms();
    let one = ada.post(server, channel, "one", None).unwrap().id();
    let own = bo.post(server, channel, "mine", None).unwrap().id();
    both(&mut ada, &mut bo, server);
    assert!(bo.note_read(server, channel, 0).unwrap());
    assert!(!bo.note_read(server, channel, 0).unwrap(), "there is nothing more to tell");
    // It waits for as long as they do not meet, also after a restart.
    drop(bo);
    let bo = Node::open(b_dir.path()).unwrap();
    assert!(readers(&ada, server, one).is_empty());
    assert_eq!(tell(&bo, &ada), 1);
    assert_eq!(tell(&bo, &ada), 0, "she has heard");
    let seen = ada.seen_by(&server, &one);
    assert_eq!(seen.len(), 1);
    assert!(seen[0].0 == bo.me() && (start..=now_ms()).contains(&seen[0].1), "{seen:?}");
    assert!(readers(&bo, server, own).is_empty() && readers(&ada, server, own).is_empty());
    drop(ada);
    let ada = Node::open(a_dir.path()).unwrap();
    assert_eq!(ada.seen_by(&server, &one), seen);
}

#[test]
fn what_arrives_late_is_not_taken_for_read() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    // Said before Bo's, but it only comes once he has read his own.
    let late = ada.post(server, channel, "said while we were apart", None).unwrap().id();
    std::thread::sleep(std::time::Duration::from_millis(3));
    bo.post(server, channel, "me too", None).unwrap();
    bo.note_read(server, channel, 0).unwrap();
    assert_eq!(tell(&bo, &ada), 0);
    both(&mut ada, &mut bo, server);
    assert_eq!(tell(&bo, &ada), 0, "he has not looked since");
    assert!(bo.note_read(server, channel, 0).unwrap());
    assert_eq!(tell(&bo, &ada), 1);
    assert_eq!(readers(&ada, server, late), [bo.me()]);
}

#[test]
fn what_was_read_before_all_this_is_not_told_as_new() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let old = ada.post(server, channel, "long ago", None).unwrap().id();
    both(&mut ada, &mut bo, server);
    let ts = bo.server(&server).unwrap().message(&old).unwrap().ts;
    assert!(!bo.note_read(server, channel, ts).unwrap());
    let new = ada.post(server, channel, "now", None).unwrap().id();
    both(&mut ada, &mut bo, server);
    assert!(bo.note_read(server, channel, ts).unwrap());
    tell(&bo, &ada);
    assert!(readers(&ada, server, old).is_empty());
    assert_eq!(readers(&ada, server, new), [bo.me()]);
}

#[test]
fn nobody_can_make_up_that_something_was_read() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let hers = ada.post(server, channel, "hers", None).unwrap().id();
    let his = bo.post(server, channel, "his", None).unwrap().id();
    both(&mut ada, &mut bo, server);
    let (_c, cy) = person("Cy");
    let far = now_ms() + 1_000_000_000;
    // A stranger, a message that is not hers, one that nobody knows, and a server that nobody knows.
    assert!(!ada.take_reads(cy.me(), server, vec![(hers, 5)]).unwrap().1);
    assert!(!ada.take_reads(bo.me(), server, vec![(his, 5), ([9; 32], 5)]).unwrap().1);
    assert!(!ada.take_reads(bo.me(), [9; 32], vec![(hers, 5)]).unwrap().1);
    assert!(!ada.take_reads(ada.me(), server, vec![(hers, 5)]).unwrap().1);
    assert!(ada.seen_by(&server, &hers).is_empty());
    // A clock that is wrong is not believed, and the first time is what counts.
    assert!(ada.take_reads(bo.me(), server, vec![(hers, far)]).unwrap().1);
    let seen = ada.seen_by(&server, &hers);
    assert!(seen[0].1 <= now_ms(), "{seen:?}");
    assert!(!ada.take_reads(bo.me(), server, vec![(hers, 5)]).unwrap().1);
    assert_eq!(ada.seen_by(&server, &hers), seen);
    let many = vec![([9; 32], 5); MAX_READS + 5];
    assert_eq!(ada.take_reads(bo.me(), server, many).unwrap().0.len(), MAX_READS);
}

#[test]
fn whoever_does_not_tell_does_not_hear_either() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    assert!(ada.tells_reads(), "until somebody turns it off");
    bo.set_tells_reads(false).unwrap();
    let hers = ada.post(server, channel, "hers", None).unwrap().id();
    let his = bo.post(server, channel, "his", None).unwrap().id();
    both(&mut ada, &mut bo, server);
    assert!(!bo.note_read(server, channel, 0).unwrap());
    assert!(ada.note_read(server, channel, 0).unwrap());
    assert_eq!((tell(&bo, &ada), tell(&ada, &bo)), (0, 1));
    assert!(readers(&bo, server, his).is_empty());
    // What was read meanwhile stays between him and himself.
    bo.set_tells_reads(true).unwrap();
    assert!(!bo.note_read(server, channel, 0).unwrap());
    assert_eq!(tell(&bo, &ada), 0);
    assert!(readers(&ada, server, hers).is_empty());
}

#[test]
fn who_read_something_goes_with_it() {
    let (a_dir, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let one = ada.post(server, channel, "one", None).unwrap().id();
    let two = ada.post(server, channel, "two", None).unwrap().id();
    both(&mut ada, &mut bo, server);
    bo.note_read(server, channel, 0).unwrap();
    assert_eq!(tell(&bo, &ada), 2);
    ada.delete(server, one).unwrap();
    drop(ada);
    let mut ada = Node::open(a_dir.path()).unwrap();
    assert!(ada.seen_by(&server, &one).is_empty());
    assert_eq!(readers(&ada, server, two), [bo.me()]);
    ada.delete_server(server).unwrap();
    assert!(ada.seen_by(&server, &two).is_empty());
}

#[test]
fn it_works_in_private_conversations_too() {
    let (_a, mut ada, _b, mut bo, _) = two_members();
    let talk = ada.open_talk(bo.me()).unwrap();
    let said = ada.post(talk, talk, "only for you", None).unwrap().id();
    hand_over(&mut ada, &mut bo, &[]);
    assert!(bo.note_read(talk, talk, 0).unwrap());
    assert_eq!(tell(&bo, &ada), 1);
    assert_eq!(readers(&ada, talk, said), [bo.me()]);
}
