//! What is left for whom, by the clock. Parcels here are handed over without a mailbox: see `earlybird-net/tests/mailbox.rs`.

use super::*;
use crate::{CheckedLoad, Load, ParcelId, Taken};

/// Leaves what everyone lacks at `now`, and returns it.
fn leave(from: &mut Node, now: u64) -> Vec<(ParcelId, Vec<Key>, Load)> {
    from.tidy_mail(now).unwrap();
    let all = from.pack(from.lacking(now));
    all.into_iter()
        .map(|one| {
            let id = crate::ParcelKey::lock(&one.load).unwrap().0.id;
            let (to, load) = (one.to.clone(), one.load.clone());
            from.was_left(id, one, now).unwrap();
            (id, to, load)
        })
        .collect()
}

fn take(to: &mut Node, from: Key, load: &Load) -> Taken {
    let me = to.me();
    to.take_load(from, CheckedLoad::new(load.clone(), me)).unwrap()
}

/// How many events there are for someone.
fn count(left: &[(ParcelId, Vec<Key>, Load)], who: Key) -> usize {
    let theirs = left.iter().filter(|(_, to, _)| to.contains(&who));
    let events = theirs.map(|(.., load)| match load {
        Load::Letters(events) | Load::Events { events, .. } => events.len(),
        Load::File(_) => 0,
    });
    events.sum()
}

/// They are connected, and say what they have.
fn meet(a: &mut Node, b: &mut Node, server: ServerId) {
    both(a, b, server);
    for _ in 0..2 {
        let (me, has) = (a.me(), a.vector(&server));
        let number = has.get(&b.me()).copied().unwrap_or(0);
        b.note_known(&server, me, number).unwrap();
        std::mem::swap(a, b);
    }
}

#[test]
fn only_what_someone_lacks_is_left_and_only_once() {
    let (a_dir, mut ada, _b, mut bo, server) = two_members();
    meet(&mut ada, &mut bo, server);
    let (channel, now) = (general(&ada, server), now_ms());
    assert!(ada.lacking(now).is_empty());
    ada.post(server, channel, "one", None).unwrap();
    ada.post(server, channel, "two", None).unwrap();
    let left = leave(&mut ada, now);
    assert_eq!((left.len(), count(&left, bo.me())), (1, 2));
    assert!(ada.lacking(now).is_empty());
    // Also after a restart.
    drop(ada);
    let mut ada = Node::open(a_dir.path()).unwrap();
    assert!(ada.lacking(now).is_empty());
    ada.post(server, channel, "three", None).unwrap();
    assert_eq!(count(&leave(&mut ada, now), bo.me()), 1);

    let (id, _, load) = &left[0];
    assert!(matches!(take(&mut bo, ada.me(), load), Taken::Events(..)));
    assert!(matches!(take(&mut bo, ada.me(), load), Taken::Known));
    assert_eq!(texts(&bo, server), ["one", "two"]);
    // Once they meet, the parcels do not matter any more.
    assert!(ada.still_waits_for(id, &[]).unwrap() && !ada.still_waits_for(id, &[]).unwrap());
    assert_eq!(ada.waiting_parcels().len(), 1);
    meet(&mut ada, &mut bo, server);
    ada.tidy_mail(now).unwrap();
    assert!(ada.waiting_parcels().is_empty() && ada.mail.left.is_empty() && ada.mail.parcels.is_empty());
    assert_eq!(texts(&bo, server), ["one", "two", "three"]);
}

#[test]
fn what_lapses_is_left_again_for_a_while() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    meet(&mut ada, &mut cy, server);
    meet(&mut ada, &mut bo, server);
    let talk = ada.open_talk(bo.me()).unwrap();
    ada.post(talk, talk, "psst", None).unwrap();
    ada.post(server, general(&ada, server), "hello", None).unwrap();
    let now = now_ms();
    let left = leave(&mut ada, now);
    // A key and a message for Bo. One parcel for both of what was said to both.
    assert_eq!((left.len(), count(&left, bo.me()), count(&left, cy.me())), (2, 3, 1));
    let shared = left.iter().find(|(_, to, _)| to.len() == 2).unwrap().0;
    ada.still_waits_for(&shared, &[bo.me()]).unwrap();
    assert!(leave(&mut ada, now + 29 * DAY - 1000).is_empty());
    // Cy has it.
    let again = leave(&mut ada, now + 29 * DAY);
    assert_eq!((count(&again, bo.me()), count(&again, cy.me())), (3, 0));
    assert_eq!(count(&leave(&mut ada, now + 60 * DAY), bo.me()), 3);
    assert!(leave(&mut ada, now + 91 * DAY).is_empty());
}

#[test]
fn whoever_is_put_out_hears_that_and_nothing_after() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    meet(&mut ada, &mut bo, server);
    let channel = general(&ada, server);
    ada.post(server, channel, "before", None).unwrap();
    ada.remove_member(server, bo.me(), false, "enough").unwrap();
    ada.post(server, channel, "after", None).unwrap();
    let left = leave(&mut ada, now_ms());
    assert_eq!(count(&left, bo.me()), 2);
    assert!(matches!(take(&mut bo, ada.me(), &left[0].2), Taken::Events(..)));
    assert_eq!(texts(&bo, server), ["before"]);
    assert!(!bo.my_servers().contains(&server));
    // What Bo hears later is not for him any more.
    assert!(matches!(take(&mut bo, ada.me(), &left[0].2), Taken::Unwanted));
}

#[test]
fn someone_who_joined_meanwhile_is_heard_and_a_stranger_is_not() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    meet(&mut ada, &mut bo, server);
    // Ada is away. Bo lets Cy in, and Cy lets Dee in. Both write.
    let ((_c, mut cy), (_d, mut dee), (_e, mut eve)) = (person("Cy"), person("Dee"), person("Eve"));
    cy.join(bo.invite(server, DAY).unwrap()).unwrap();
    meet(&mut bo, &mut cy, server);
    dee.join(cy.invite(server, DAY).unwrap()).unwrap();
    meet(&mut cy, &mut dee, server);
    let channel = general(&ada, server);
    cy.post(server, channel, "hi, I am new", None).unwrap();
    dee.post(server, channel, "me too", None).unwrap();
    let from_dee = leave(&mut dee, now_ms());
    let from_cy = leave(&mut cy, now_ms());
    let for_ada =
        |left: &[(ParcelId, Vec<Key>, Load)]| left.iter().find(|(_, to, _)| to.contains(&ada.me())).unwrap().2.clone();
    let (dees, cys) = (for_ada(&from_dee), for_ada(&from_cy));
    // Nobody Ada knows let Dee in, until she hears of Cy.
    assert!(matches!(take(&mut ada, dee.me(), &dees), Taken::Unknown));
    assert!(matches!(take(&mut ada, cy.me(), &cys), Taken::Events(..)));
    assert!(matches!(take(&mut ada, dee.me(), &dees), Taken::Events(..)));
    assert_eq!(texts(&ada, server), ["hi, I am new", "me too"]);

    // Eve has seen what they say, as from someone's disk. It does not come from her.
    assert!(matches!(take(&mut ada, eve.me(), &cys), Taken::Unknown));
    let (elsewhere, _) = eve.create_server("Elsewhere").unwrap();
    let theirs = Load::Events { server: elsewhere, events: eve.missing_for(&elsewhere, &Default::default()) };
    assert!(matches!(take(&mut ada, eve.me(), &theirs), Taken::Unwanted));
    let talk = Load::Letters(Vec::new());
    assert!(matches!(take(&mut ada, eve.me(), &talk), Taken::Unknown));
}

#[test]
fn someone_new_in_a_group_gets_what_they_need_from_whoever_added_them() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    for _ in 0..2 {
        meet(&mut ada, &mut cy, server);
        meet(&mut ada, &mut bo, server);
    }
    let group = ada.start_group("trip", &[bo.me()], None).unwrap();
    let everyone = [ada.me(), bo.me()];
    hand_over(&mut ada, &mut bo, &everyone);
    bo.post(group, group, "old news", None).unwrap();
    hand_over(&mut bo, &mut ada, &everyone);
    ada.add_to_group(group, &[cy.me()]).unwrap();
    ada.post(group, group, "welcome", None).unwrap();
    let (left, c) = (leave(&mut ada, now_ms()), cy.me());
    for (_, _, load) in left.iter().filter(|(_, to, load)| to.contains(&c) && matches!(load, Load::Letters(_))) {
        take(&mut cy, ada.me(), load);
    }
    assert_eq!(said_in(&cy, group), ["welcome"]);
    assert_eq!(cy.talk(&group).unwrap().about().name, "trip");
    // Bo did not add Cy, and leaves only what he said.
    let from_bo = leave(&mut bo, now_ms());
    assert!(!from_bo.iter().any(|(_, to, load)| to.contains(&c) && matches!(load, Load::Letters(_))));
}

#[test]
fn delivery_says_where_it_is() {
    let (_a, mut ada, _b, bo, _) = two_members();
    let talk = ada.open_talk(bo.me()).unwrap();
    ada.post(talk, talk, "psst", None).unwrap();
    let delivery = |waiting: &[&Node], mailed: &[&Node]| {
        let keys = |nodes: &[&Node]| nodes.iter().map(|node| node.me()).collect();
        Delivery { waiting: keys(waiting), mailed: keys(mailed), holders: 0 }
    };
    assert_eq!(ada.delivery(&talk), delivery(&[&bo], &[]));
    let left = leave(&mut ada, now_ms());
    let letters = left.iter().find(|(.., load)| matches!(load, Load::Letters(_))).unwrap().0;
    assert_eq!(ada.delivery(&talk), delivery(&[&bo], &[&bo]));
    ada.post(talk, talk, "one more", None).unwrap();
    assert_eq!(ada.delivery(&talk), delivery(&[&bo], &[]));
    ada.still_waits_for(&letters, &[]).unwrap();
    leave(&mut ada, now_ms());
    assert_eq!(ada.delivery(&talk), delivery(&[&bo], &[&bo]));
    // Off: nothing more goes there.
    ada.set_leaves_mail(false).unwrap();
    ada.post(talk, talk, "and this", None).unwrap();
    assert!(ada.lacking(now_ms()).is_empty());
}

#[test]
fn files_go_to_those_who_lack_them() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, 60_000).unwrap()).unwrap();
    both(&mut ada, &mut cy, server);
    both(&mut ada, &mut bo, server);
    let folder = tempfile::tempdir().unwrap();
    let share = |ada: &mut Node, name: &str, bytes: u64| {
        let path = folder.path().join(name);
        std::fs::File::create(&path).unwrap().set_len(bytes).unwrap();
        let what = crate::share::gather(&[path], &folder.path().join("data"), &mut |_, _| true).unwrap();
        let general = ada.server(&server).unwrap().channels[0].id;
        ada.share_files(server, general, &what).unwrap();
        what.shared.id
    };
    let small = share(&mut ada, "small.bin", 100 * 1024 * 1024);
    let large = share(&mut ada, "large.bin", 100 * 1024 * 1024 + 1);
    let (now, both) = (now_ms(), BTreeSet::from([bo.me(), cy.me()]));
    assert_eq!(ada.lacking_files(now), BTreeMap::from([(small, both)]));
    assert!(ada.lacks_file(&large, now).is_empty());

    // Bo is to fetch the small one by himself.
    meet(&mut ada, &mut bo, server);
    let cards = bo.recent_cards(now_ms());
    let by_itself = |id| cards.iter().find(|card| card.what.id == id).unwrap().by_itself;
    assert!(by_itself(small) && !by_itself(large));
    assert!(ada.recent_cards(now).is_empty(), "nobody fetches their own");
    ada.has_file(&small, bo.me()).unwrap();
    assert_eq!(ada.lacks_file(&small, now), BTreeSet::from([cy.me()]));

    // For Cy it goes in the mailbox. Only then does it wait there.
    let load = crate::FileLoad { share: small, list: 1, bytes: 2, pieces: vec![[0; 32]] };
    let (key, _) = crate::ParcelKey::lock(&Load::File(load.clone())).unwrap();
    let mut parcel = crate::FileParcel { key, load, at: now, whole: false, waiting: BTreeSet::from([cy.me()]) };
    ada.set_file_parcel(&small, Some(parcel.clone())).unwrap();
    assert!(ada.file_waits_for(&small).is_empty() && !ada.lacks_file(&small, now).is_empty());
    parcel.whole = true;
    ada.set_file_parcel(&small, Some(parcel.clone())).unwrap();
    assert_eq!(ada.file_waits_for(&small), [cy.me()]);
    assert!(ada.lacks_file(&small, now).is_empty() && ada.files_to_take_back().is_empty());
    ada.file_still_waits_for(&small, &[]).unwrap();
    assert!(ada.file_parcel(&small).is_none() && ada.lacks_file(&small, now).is_empty());

    // It is taken back with its message.
    ada.set_file_parcel(&small, Some(parcel)).unwrap();
    ada.stop_sharing_files(&small).unwrap();
    assert_eq!(ada.files_to_take_back().len(), 1);
    ada.set_file_parcel(&small, None).unwrap();
    ada.tidy_file_mail(now).unwrap();
    assert!(ada.mail.files.is_empty());
    let message = cards.iter().find(|card| card.what.id == small).unwrap().message;
    assert!(bo.card_stands(&server, &message, &small));
    ada.delete(server, message).unwrap();
    meet(&mut ada, &mut bo, server);
    assert!(!bo.card_stands(&server, &message, &small));
}
