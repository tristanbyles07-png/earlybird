use super::*;
use crate::node::limits::{Limits, weight};

/// Bo takes in this little.
fn careful(bo: &mut Node, change: impl FnOnce(&mut Limits)) {
    change(&mut bo.gate.limits);
}

fn say_much(node: &mut Node, server: ServerId, times: usize) {
    let channel = general(node, server);
    for n in 0..times {
        node.post(server, channel, &format!("{n} {}", "x".repeat(500)), None).unwrap();
    }
}

fn hand_over(from: &Node, to: &mut Node, server: ServerId) -> Ingested {
    let missing = from.missing_for(&server, &to.have(&server, &from.me()));
    to.ingest(server, Checked::all(missing), false).unwrap()
}

#[test]
fn someone_who_sends_too_much_in_a_day_waits() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    careful(&mut bo, |limits| limits.a_day = 20_000);
    say_much(&mut ada, server, 100);
    let taken = hand_over(&ada, &mut bo, server);
    assert!((5..20).contains(&taken.new.len()), "{} were taken in", taken.new.len());
    assert_eq!(taken.over, BTreeSet::from([ada.me()]));
    // The first ones, with none left out between them, so that the rest can follow.
    assert!(texts(&bo, server).iter().enumerate().all(|(n, text)| text.starts_with(&format!("{n} "))));

    // Tomorrow there is room for more.
    let kept = bo.vector(&server)[&ada.me()];
    careful(&mut bo, |limits| limits.a_day = 10_000_000);
    bo.gate.next_day();
    let taken = hand_over(&ada, &mut bo, server);
    assert!(taken.over.is_empty());
    assert!(bo.vector(&server)[&ada.me()] > kept);
    assert_eq!(ada.server(&server), bo.server(&server));
}

#[test]
fn a_long_history_arrives_all_at_once() {
    let (_a, mut ada) = person("Ada");
    let (server, _) = ada.create_server("Friends").unwrap();
    let channel = general(&ada, server);
    let secret = ada.secret_key();
    let old = now_ms() - 30 * DAY;
    // What was said a month ago.
    let first = ada.vector(&server)[&ada.me()] + 1;
    let events = (0..100).map(|n| {
        let text = format!("{n} {}", "x".repeat(500));
        let action = Action::Post { channel, text, reply_to: None };
        let body = Body { server: Some(server), author: ada.me(), seq: first + n, ts: old + n, action };
        SignedEvent::sign(&body, &secret).unwrap()
    });
    let events: Vec<_> = events.collect();
    ada.ingest(server, Checked::all(events), false).unwrap();
    let (_b, mut bo) = person("Bo");
    careful(&mut bo, |limits| limits.a_day = 20_000);
    bo.join(ada.invite(server, DAY).unwrap()).unwrap();
    let taken = hand_over(&ada, &mut bo, server);
    assert!(taken.over.is_empty());
    assert!(taken.new.len() > 100);
}

#[test]
fn nobody_can_keep_more_than_their_share_here() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    careful(&mut bo, |limits| limits.each = 30_000);
    say_much(&mut ada, server, 100);
    assert!(!hand_over(&ada, &mut bo, server).over.is_empty());
    let kept: u64 =
        bo.servers[&server].events.iter().filter(|(b, _)| b.author == ada.me()).map(|(_, e)| weight(e)).sum();
    assert!(kept <= 30_000, "{kept}");
    // Others are still heard, and nobody else is asked for what Ada said too much.
    let cy = person("Cy").1;
    assert_eq!(bo.have(&server, &cy.me())[&ada.me()], u64::MAX);
    assert_eq!(bo.have(&server, &ada.me()), bo.vector(&server));
    say_much(&mut bo, server, 1);
}

#[test]
fn made_up_people_share_what_one_has() {
    let (_a, ada, _b, mut bo, server) = two_members();
    careful(&mut bo, |limits| limits.strangers = 20_000);
    let channel = general(&ada, server);
    let events = (0..100).map(|_| {
        let secret = SecretKey::generate();
        let action = Action::Post { channel, text: "x".repeat(500), reply_to: None };
        let author = *secret.public().as_bytes();
        SignedEvent::sign(&Body { server: Some(server), author, seq: 1, ts: now_ms(), action }, &secret).unwrap()
    });
    let taken = bo.ingest(server, Checked::all(events.collect()), false).unwrap();
    assert!((5..20).contains(&taken.new.len()), "{} were taken in", taken.new.len());
    assert!(bo.server(&server).unwrap().messages(&channel).is_empty());
}

#[test]
fn a_full_disk_takes_nothing_in_but_what_we_write() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    careful(&mut bo, |limits| limits.spare = u64::MAX);
    bo.gate.next_day();
    say_much(&mut ada, server, 1);
    assert!(bo.is_full());
    assert!(hand_over(&ada, &mut bo, server).new.is_empty());
    say_much(&mut bo, server, 1);
    careful(&mut bo, |limits| limits.spare = 0);
    bo.gate.next_day();
    assert_eq!(hand_over(&ada, &mut bo, server).new.len(), 1);
    assert_eq!(texts(&bo, server).len(), 2);
}

#[test]
fn the_pictures_of_a_server_have_an_end() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    careful(&mut bo, |limits| limits.pictures = 1000);
    for n in 0..4 {
        ada.add_asset(server, AssetKind::Emoji, &format!("one{n}"), &[n; 600]).unwrap();
    }
    sync(&ada, &mut bo, server);
    let mut fetched = 0;
    while let Some((id, _)) = bo.missing_pictures().first().cloned() {
        bo.add_picture(&ada.picture(&id).unwrap()).unwrap();
        fetched += 1;
    }
    assert_eq!(fetched, 2);
}

#[test]
fn private_messages_have_a_limit_too_and_are_not_lost() {
    let (_a, mut ada, _b, mut bo, _server) = two_members();
    let talk = ada.open_talk(bo.me()).unwrap();
    for n in 0..50 {
        ada.post(talk, talk, &format!("{n} {}", "x".repeat(500)), None).unwrap();
    }
    careful(&mut bo, |limits| limits.a_day = 20_000);
    let hand = |ada: &Node| {
        let letters = ada.letters_for(&bo_key(ada), &BTreeSet::new(), &BTreeSet::new());
        CheckedLetters::new(letters.into_iter().map(|(_, letter)| letter).collect())
    };
    let (got, new) = bo.take_letters(ada.me(), hand(&ada)).unwrap();
    assert!(new && (5..40).contains(&got.len()), "{} arrived", got.len());
    ada.letters_arrived(&bo.me(), &got).unwrap();
    careful(&mut bo, |limits| limits.a_day = 10_000_000);
    bo.gate.next_day();
    let (got, _) = bo.take_letters(ada.me(), hand(&ada)).unwrap();
    ada.letters_arrived(&bo.me(), &got).unwrap();
    assert_eq!(bo.server(&talk).unwrap().messages(&talk).len(), 50);
}

fn bo_key(ada: &Node) -> Key {
    *ada.contacts().first().unwrap()
}
