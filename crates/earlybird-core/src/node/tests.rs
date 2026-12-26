use super::*;
use crate::{
    AssetKind, AutoMod, Bird, ChannelKind, Checked, Custom, EventId, Gathering, MAX_PICTURE_BYTES, Part, Pictures,
    Power, Rank, RoleInfo, Talk, TalkId, TicketProof, picture_id,
};
use std::time::Instant;
use tempfile::TempDir;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::GetCurrentProcess;

mod compat;
mod deleted;
mod limits;
mod locking;
mod mail;
mod reads;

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
    to.ingest(server, Checked::all(missing), true).unwrap();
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
    assert_eq!(ada.server(&server).unwrap().message(&reply).unwrap().replies, [first]);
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
    assert!(bo.remove_member(server, ada.me(), true, "").is_err());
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
    ada.remove_member(server, bo.me(), true, "").unwrap();
    ada.ingest(server, Checked::all(vec![sneaky]), true).unwrap();
    assert_eq!(texts(&ada, server), ["before"]);
    assert!(!ada.may_sync(&server, &bo.me(), Some(&old_invite)));
    sync(&ada, &mut bo, server);
    assert!(bo.my_servers().is_empty());
}

#[test]
fn a_kicked_member_can_be_invited_back() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    ada.remove_member(server, bo.me(), false, "").unwrap();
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
    ada.remove_member(server, bo.me(), false, "").unwrap();
    assert!(!ada.may_sync(&server, &bo.me(), Some(&old)));
    let history = ada.removal_history(&server, &bo.me(), &bo.vector(&server)).unwrap();
    bo.ingest(server, Checked::all(history), true).unwrap();
    assert!(bo.my_servers().is_empty());
    bo.join(old).unwrap();
    bo.ingest(server, Checked::all(Vec::new()), true).unwrap();
    assert!(bo.my_servers().is_empty() && bo.pending_invites().is_empty());
}

#[test]
fn everything_said_is_there_after_a_restart() {
    let (dir, mut ada, _b, mut bo, server) = two_members();
    let (channel, online) = (general(&ada, server), [ada.me(), bo.me()]);
    let id = ada.post(server, channel, "hello", None).unwrap().id();
    both(&mut ada, &mut bo, server);
    bo.post(server, channel, "hi Ada", Some(id)).unwrap();
    bo.toggle_reaction(server, id, "👋").unwrap();
    both(&mut ada, &mut bo, server);
    let talk = ada.open_talk(bo.me()).unwrap();
    ada.post(talk, talk, "just for you", None).unwrap();
    hand_over(&mut ada, &mut bo, &online);
    bo.post(talk, talk, "thanks", None).unwrap();
    hand_over(&mut bo, &mut ada, &online);
    let notes = ada.open_talk(ada.me()).unwrap();
    ada.post(notes, notes, "buy milk", None).unwrap();
    ada.keep_half_written(&talk, "about the surprise party").unwrap();
    ada.keep_half_written(&channel, "soon gone").unwrap();
    ada.keep_half_written(&channel, " ").unwrap();
    let places = [server, talk, notes];
    let before = places.map(|place| ada.server(&place).unwrap().clone());
    drop(ada);
    assert!(!on_disk(dir.path(), b"surprise"), "it may be meant for a private conversation");

    // Bo goes on while Ada is away.
    bo.post(server, channel, "are you there", None).unwrap();
    bo.post(talk, talk, "or here", None).unwrap();
    let mut ada = Node::open(dir.path()).unwrap();
    for (place, before) in places.iter().zip(&before) {
        assert_eq!(ada.server(place), Some(before));
    }
    assert_eq!(ada.half_written(&talk).as_deref(), Some("about the surprise party"));
    assert_eq!(ada.half_written(&channel), None);
    both(&mut ada, &mut bo, server);
    hand_over(&mut bo, &mut ada, &online);
    assert_eq!(texts(&ada, server), ["hello", "hi Ada", "are you there"]);
    assert_eq!(said_in(&ada, talk), ["just for you", "thanks", "or here"]);
}

/// Prints how long it takes to open with a long history, and how much memory that takes. Run with
/// `--release -- --ignored --nocapture long_history`.
#[test]
#[ignore = "a measurement"]
fn how_a_long_history_opens() {
    const MESSAGES: u64 = 100_000;
    let memory = || {
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        // SAFETY: the size given is that of what is filled in.
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size_of_val(&counters) as u32) }.unwrap();
        counters.PagefileUsage as f64 / 1e6
    };
    let (dir, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let first = bo.post(server, channel, "the first", None).unwrap().verify().unwrap();
    let more = (1..MESSAGES).map(|n| {
        let text = format!("message number {n}, about as long as one mostly is");
        Body {
            seq: first.seq + n,
            ts: first.ts + n / 1000,
            action: Action::Post { channel, text, reply_to: None },
            ..first.clone()
        }
    });
    let mut events = bo.missing_for(&server, &ada.vector(&server));
    events.extend(side_by_side(more.collect(), |body| SignedEvent::sign(&body, &bo.secret).ok()));
    // Nobody says that much in a day.
    ada.gate.limits.a_day = u64::MAX / DAY;
    let start = Instant::now();
    ada.ingest(server, Checked::all(events), true).unwrap();
    println!("{MESSAGES} messages taken in: {:.0?}", start.elapsed());
    let start = Instant::now();
    ada.post(server, channel, "one more", None).unwrap();
    println!("one more written: {:.1?}", start.elapsed());
    drop(ada);
    let before = memory();
    let start = Instant::now();
    let ada = Node::open(dir.path()).unwrap();
    println!("opened: {:.0?}, {:.0} MB", start.elapsed(), memory() - before);
    assert_eq!(texts(&ada, server).len() as u64, MESSAGES + 1);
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
    assert!(bo.ingest(server, Checked::all(vec![event]), true).unwrap().new.is_empty());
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
        cy.ingest(server, Checked::all(vec![event]), true).unwrap();
    }
    both(&mut ada, &mut cy, server);
    both(&mut ada, &mut bo, server);
    assert_eq!(ada.server(&server), cy.server(&server));
    assert_eq!(ada.server(&server), bo.server(&server));
}

/// Whether any file in the folder contains `needle`.
fn on_disk(dir: &Path, needle: &[u8]) -> bool {
    std::fs::read_dir(dir).unwrap().any(|file| {
        let bytes = std::fs::read(file.unwrap().path()).unwrap_or_default();
        bytes.windows(needle.len()).any(|part| part == needle)
    })
}

#[test]
fn a_new_identity_key_never_reaches_the_disk_in_the_clear() {
    let (dir, ada) = person("Ada");
    let clear = ada.secret_key().to_bytes();
    assert!(!on_disk(dir.path(), &clear));
    drop(ada);
    assert!(!on_disk(dir.path(), &clear));
}

#[test]
fn a_key_stored_in_the_clear_is_locked_and_wiped_and_stays_the_same_person() {
    let (dir, mut ada) = person("Ada");
    let (server, _) = ada.create_server("Friends").unwrap();
    let (me, clear) = (ada.me(), ada.secret_key().to_bytes());
    // As version 0.1.0 left it.
    ada.store.set_meta(SECRET_KEY, &clear).unwrap();
    drop(ada);
    assert!(on_disk(dir.path(), &clear));

    let ada = Node::open(dir.path()).unwrap();
    assert_eq!((ada.me(), ada.my_servers()), (me, vec![server]));
    // Version 0.1.0 takes only 32 bytes, so it stops instead of making a new identity.
    assert_ne!(ada.store.meta(SECRET_KEY).unwrap().unwrap().len(), 32);
    assert_eq!(ada.store.meta(TRACES).unwrap(), None);
    assert!(!on_disk(dir.path(), &clear), "while open");
    drop(ada);
    assert!(!on_disk(dir.path(), &clear), "once closed");
    assert_eq!(Node::open(dir.path()).unwrap().me(), me);
}

#[test]
fn a_key_that_does_not_open_is_reported_and_left_alone() {
    let (dir, ada) = person("Ada");
    let mut locked = ada.store.meta(SECRET_KEY).unwrap().unwrap();
    *locked.last_mut().unwrap() ^= 1;
    ada.store.set_meta(SECRET_KEY, &locked).unwrap();
    drop(ada);
    assert!(Node::open(dir.path()).is_err());
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.meta(SECRET_KEY).unwrap().unwrap(), locked);
}

#[test]
fn a_restored_owner_gets_their_server_back_from_a_friend() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    ada.post(server, channel, "before", None).unwrap();
    both(&mut ada, &mut bo, server);
    let me = ada.me();
    let text = ada.backup().seal("correct horse battery").unwrap();
    drop(ada);

    let dir = TempDir::new().unwrap();
    let mut ada = Node::open(dir.path()).unwrap();
    assert_ne!(ada.me(), me);
    ada.restore(&Backup::open(&text, "correct horse battery").unwrap()).unwrap();
    assert_eq!((ada.me(), ada.display_name().as_deref()), (me, Some("Ada")));

    ada.join(bo.invite(server, DAY).unwrap()).unwrap();
    both(&mut bo, &mut ada, server);
    assert_eq!(ada.server(&server).unwrap().rank_of(&me), Some(crate::Rank::Owner));
    ada.post(server, channel, "after", None).unwrap();
    both(&mut ada, &mut bo, server);
    assert_eq!(texts(&bo, server), ["before", "after"]);
    assert_eq!(ada.server(&server), bo.server(&server));
    drop(ada);
    assert_eq!(Node::open(dir.path()).unwrap().me(), me);
}

#[test]
fn a_backup_never_replaces_an_identity_in_use() {
    let (_a, ada, _b, mut bo, server) = two_members();
    let me = bo.me();
    assert!(bo.restore(&ada.backup()).is_err());
    assert_eq!(bo.me(), me);
    // Nor one that is waiting to join.
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    assert!(cy.restore(&ada.backup()).is_err());
}

#[test]
fn leaving_after_a_second_invite_is_final() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    bo.join(ada.invite(server, DAY).unwrap()).unwrap();
    bo.leave(server).unwrap();
    let channel = general(&ada, server);
    ada.post(server, channel, "still there?", None).unwrap();
    both(&mut ada, &mut bo, server);
    assert!(bo.my_servers().is_empty());
}

/// A friend's copy where Bo, a plain member, has already said something, and Bo starting over from a backup.
fn bo_starts_over() -> (TempDir, Node, TempDir, Node, ServerId) {
    let (ad, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    bo.post(server, channel, "one", None).unwrap();
    bo.post(server, channel, "two", None).unwrap();
    both(&mut ada, &mut bo, server);
    let (dir, mut fresh) = person("New");
    fresh.restore(&bo.backup()).unwrap();
    fresh.join(ada.invite(server, DAY).unwrap()).unwrap();
    (ad, ada, dir, fresh, server)
}

#[test]
fn nothing_is_said_until_all_the_history_is_back() {
    let (_a, mut ada, dir, mut bo, server) = bo_starts_over();
    let history = ada.missing_for(&server, &bo.vector(&server));
    let channel = general(&ada, server);
    // Everything but Bo's last message, so he already shows up as a member.
    let (last, first) = history.split_last().unwrap();
    let result = bo.ingest(server, Checked::all(first.to_vec()), false).unwrap();
    assert!(result.ours.is_empty() && !result.joined);
    assert!(bo.server(&server).unwrap().members.contains_key(&bo.me()) && bo.my_servers().is_empty());
    assert!(bo.post(server, channel, "too early", None).is_err());
    // Also after a restart.
    drop(bo);
    let mut bo = Node::open(dir.path()).unwrap();
    assert!(bo.my_servers().is_empty() && bo.post(server, channel, "too early", None).is_err());

    let result = bo.ingest(server, Checked::all(vec![last.clone()]), true).unwrap();
    assert!(result.joined && result.ours.is_empty(), "he already belongs, so there is nothing to tell the others");
    assert!(bo.pending_invites().is_empty());
    let before = ada.vector(&server)[&bo.me()];
    let next = bo.post(server, channel, "three", None).unwrap();
    assert_eq!(next.verify().unwrap().seq, before + 1);
    both(&mut ada, &mut bo, server);
    assert_eq!(texts(&ada, server), ["one", "two", "three"]);
    drop(bo);
    assert_eq!(Node::open(dir.path()).unwrap().my_servers(), vec![server]);
}

#[test]
fn history_that_stops_halfway_does_not_make_a_second_join() {
    let (_a, ada, _b, mut bo, server) = bo_starts_over();
    // Only the server's beginnings, from before Bo joined.
    let start: Vec<_> = ada.missing_for(&server, &bo.vector(&server)).into_iter().take(1).collect();
    assert!(bo.ingest(server, Checked::all(start), false).unwrap().ours.is_empty());
    assert!(!bo.vector(&server).contains_key(&bo.me()));
}

#[test]
fn pictures_are_known_to_everyone_who_shares_a_server() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let photo = ada.add_picture(b"a photo").unwrap();
    let pictures = Pictures { photo: Some(photo), banner: None };
    assert_eq!(ada.set_my_pictures(pictures).unwrap().len(), 1);
    assert!(ada.set_my_pictures(pictures).unwrap().is_empty(), "nothing changed, so there is nothing to say");
    both(&mut ada, &mut bo, server);
    assert_eq!(bo.server(&server).unwrap().pictures_of(&ada.me()), pictures);

    // Bo lacks the picture itself, and Ada is who to ask for it.
    assert_eq!(bo.missing_pictures(), [(photo, vec![ada.me()])]);
    assert!(ada.may_have_picture(&bo.me(), &photo));
    let (_s, stranger) = person("Stranger");
    assert!(!ada.may_have_picture(&stranger.me(), &photo));
    assert!(!ada.may_have_picture(&bo.me(), &picture_id(b"something private")));
    bo.add_picture(&ada.picture(&photo).unwrap()).unwrap();
    assert!(bo.missing_pictures().is_empty());

    // Someone who joins later is told as well, and says what they go by themselves.
    let (_c, mut cy) = person("Cy");
    let banner = cy.add_picture(b"a banner").unwrap();
    cy.set_my_pictures(Pictures { photo: None, banner: Some(banner) }).unwrap();
    cy.join(bo.invite(server, DAY).unwrap()).unwrap();
    both(&mut bo, &mut cy, server);
    assert_eq!(cy.missing_pictures(), [(photo, vec![ada.me(), bo.me()])]);
    assert_eq!(bo.server(&server).unwrap().pictures_of(&cy.me()).banner, Some(banner));
}

#[test]
fn pictures_nobody_uses_are_dropped_at_the_next_start() {
    let (dir, mut ada) = person("Ada");
    let (server, _) = ada.create_server("Friends").unwrap();
    let [old, new] = [b"old", b"new"].map(|data| ada.add_picture(data).unwrap());
    for id in [old, new] {
        ada.set_my_pictures(Pictures { photo: Some(id), banner: None }).unwrap();
    }
    drop(ada);
    let mut ada = Node::open(dir.path()).unwrap();
    assert_eq!(ada.my_pictures().photo, Some(new));
    assert_eq!(ada.server(&server).unwrap().pictures_of(&ada.me()).photo, Some(new));
    assert_eq!((ada.picture(&old), ada.picture(&new)), (None, Some(b"new".to_vec())));
    assert!(ada.set_my_pictures(Pictures { photo: Some(old), banner: None }).is_err());
    assert!(ada.add_picture(&vec![0; MAX_PICTURE_BYTES + 1]).is_err());
}

#[test]
fn a_restored_identity_gets_its_pictures_back() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let photo = bo.add_picture(b"Bo").unwrap();
    bo.set_my_pictures(Pictures { photo: Some(photo), banner: None }).unwrap();
    both(&mut ada, &mut bo, server);
    let dir = TempDir::new().unwrap();
    let mut fresh = Node::open(dir.path()).unwrap();
    fresh.restore(&bo.backup()).unwrap();
    fresh.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut fresh, server);
    assert_eq!(fresh.my_pictures().photo, Some(photo));
    assert_eq!(fresh.missing_pictures(), [(photo, vec![ada.me()])], "the picture itself comes from a friend");
}

#[test]
fn birds_are_known_on_servers_and_to_friends() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let owl = Bird::default().with(Part::Kind, 1).with(Part::Hat, 4);
    assert_eq!((ada.my_bird(), ada.server(&server).unwrap().bird_of(&ada.me())), (None, None));
    assert_eq!(ada.set_my_bird(owl).unwrap().len(), 1);
    assert!(ada.set_my_bird(owl).unwrap().is_empty(), "nothing changed, so there is nothing to say");
    both(&mut ada, &mut bo, server);
    assert_eq!(bo.server(&server).unwrap().bird_of(&ada.me()), Some(owl));

    // Someone who joins with one says so, and an identity that is restored gets its own back.
    let (_c, mut cy) = person("Cy");
    cy.set_my_bird(owl.with(Part::Hat, 0)).unwrap();
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut cy, server);
    assert_eq!(ada.server(&server).unwrap().bird_of(&cy.me()), Some(owl.with(Part::Hat, 0)));
    let dir = TempDir::new().unwrap();
    let mut fresh = Node::open(dir.path()).unwrap();
    fresh.restore(&ada.backup()).unwrap();
    fresh.join(bo.invite(server, DAY).unwrap()).unwrap();
    both(&mut bo, &mut fresh, server);
    assert_eq!(fresh.my_bird(), Some(owl));
}

#[test]
fn friends_know_each_others_birds_without_a_server() {
    let (_a, mut ada, b, mut bo) = two_strangers();
    let (at_ada, at_bo) = (ada.me(), bo.me());
    let owl = Bird::default().with(Part::Kind, 1);
    ada.set_my_bird(owl).unwrap();
    assert!(ada.bird_for(&at_bo).is_none() && !bo.take_bird(at_ada, owl).unwrap(), "they are strangers");
    ada.ask_friend(at_bo, "Bo", Some(CODE), "").unwrap();
    meet(&mut ada, &mut bo);
    assert_eq!(ada.bird_for(&at_bo), Some(owl));
    assert!(bo.take_bird(at_ada, owl).unwrap() && !bo.take_bird(at_ada, owl).unwrap());
    bo.answer_friend(at_ada, true).unwrap();
    meet(&mut ada, &mut bo);
    let talk = ada.open_talk(at_bo).unwrap();
    ada.post(talk, talk, "hello", None).unwrap();
    hand_over(&mut ada, &mut bo, &[]);
    assert_eq!(bo.server(&talk).unwrap().bird_of(&at_ada), Some(owl));
    drop(bo);
    let bo = Node::open(b.path()).unwrap();
    assert_eq!(bo.bird_of_friend(&at_ada), Some(owl));
}

#[test]
fn messages_are_pinned_by_those_who_look_after_them() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let pinned = |node: &Node| -> Vec<String> {
        node.server(&server).unwrap().pinned(&channel).map(|message| message.text.clone()).collect()
    };
    let first = ada.post(server, channel, "the address", None).unwrap().id();
    let second = ada.post(server, channel, "the time", None).unwrap().id();
    both(&mut ada, &mut bo, server);
    assert!(bo.pin(server, first, true).is_err(), "Bo is only a member");
    for id in [first, second, first] {
        ada.pin(server, id, true).unwrap();
    }
    both(&mut ada, &mut bo, server);
    assert_eq!(pinned(&bo), ["the address", "the time"], "each once, the last one first");
    ada.edit(server, second, "another time").unwrap();
    ada.pin(server, first, false).unwrap();
    both(&mut ada, &mut bo, server);
    assert_eq!(pinned(&bo), ["another time"]);
    ada.delete(server, second).unwrap();
    both(&mut ada, &mut bo, server);
    assert!(pinned(&bo).is_empty() && !bo.server(&server).unwrap().is_pinned(&second));
    assert!(ada.pin(server, second, true).is_err(), "it is gone");

    // So many, and no more. What takes the place of another needs no room.
    let ids: Vec<_> = (0..51).map(|n| ada.post(server, channel, &format!("{n}"), None).unwrap().id()).collect();
    ids[..50].iter().for_each(|id| drop(ada.pin(server, *id, true).unwrap()));
    assert!(ada.pin(server, ids[50], true).is_err());
    ada.pin(server, ids[3], true).unwrap();
    ada.delete(server, ids[7]).unwrap();
    ada.pin(server, ids[50], true).unwrap();
}

#[test]
fn anyone_in_a_private_conversation_may_pin() {
    let (_a, mut ada, _b, mut bo, _) = two_members();
    let talk = ada.open_talk(bo.me()).unwrap();
    ada.post(talk, talk, "the key is under the mat", None).unwrap();
    let b = bo.me();
    hand_over(&mut ada, &mut bo, &[b]);
    let id = bo.server(&talk).unwrap().messages(&talk)[0].id;
    bo.pin(talk, id, true).unwrap();
    let a = ada.me();
    hand_over(&mut bo, &mut ada, &[a]);
    assert!(ada.server(&talk).unwrap().is_pinned(&id));
}

/// Whatever is quicker than starting over must come to the same. Events of every kind arrive one by one, shuffled a
/// little or a lot.
#[test]
fn late_events_come_to_the_same_as_a_full_replay() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut cy, server);
    both(&mut ada, &mut bo, server);
    let channel = general(&ada, server);
    // Bo may delete what others said, now and then.
    let helper = ada.set_role(server, None, role("Helper", &[Power::Messages])).unwrap().id();
    let hour = 60 * 60 * 1000;
    let plan = Gathering {
        name: "Film night".into(),
        about: String::new(),
        channel: None,
        starts: now_ms() + hour,
        ends: now_ms() + 2 * hour,
    };
    let film = ada.schedule(server, None, plan).unwrap().id();
    both(&mut ada, &mut bo, server);
    both(&mut ada, &mut cy, server);
    let bo_key = bo.me();
    let mut seed = 7u64;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % below
    };
    let (mut said, mut places) = (Vec::new(), vec![channel]);
    for n in 0..240 {
        let chosen = random(3);
        let who = match chosen {
            0 => &mut ada,
            1 => &mut bo,
            _ => &mut cy,
        };
        let about = (!said.is_empty()).then(|| said[random(said.len())]);
        let place = places[random(places.len())];
        // Some of these are refused, which is fine.
        let _ = match (random(16), about) {
            (0, Some(id)) => who.edit(server, id, "changed").map(drop),
            (1 | 2, Some(id)) => who.toggle_reaction(server, id, ["👀", "🔥"][random(2)]).map(drop),
            (3, Some(id)) => who.delete(server, id).map(drop),
            (4, _) => who.set_display_name(&format!("Name {n}")).map(drop),
            (5, Some(id)) => who.open_thread(server, id, &format!("About {n}")).map(|e| places.push(e.id())),
            (6, _) => who.attend(server, film, random(2) == 0).map(drop),
            (7, _) if chosen == 0 && random(2) == 0 => who.give_role(server, helper, bo_key, None).map(drop),
            (7, _) if chosen == 0 => who.take_role(server, helper, bo_key).map(drop),
            (8, _) if n % 5 == 0 => who.create_channel(server, &format!("Room {n}")).map(|e| places.push(e.id())),
            (10, Some(id)) => who.pin(server, id, random(3) > 0).map(drop),
            (9, Some(id)) => who.post(server, place, &format!("answer {n}"), Some(id)).map(|e| said.push(e.id())),
            _ => who.post(server, place, &format!("say {n}"), None).map(|e| said.push(e.id())),
        };
        if random(4) == 0 {
            both(&mut ada, &mut bo, server);
            both(&mut ada, &mut cy, server);
        }
        if n == 160 {
            let key = cy.me();
            ada.remove_member(server, key, false, "").unwrap();
            both(&mut ada, &mut bo, server);
        }
    }
    both(&mut ada, &mut bo, server);
    let history = ada.missing_for(&server, &VersionVector::new());
    assert!(history.len() > 100);
    let mut slotted_in = 0;
    for reach in [2, 6, history.len()] {
        let (_d, mut dee) = person("Dee");
        dee.join(ada.invite(server, DAY).unwrap()).unwrap();
        let mut shuffled = history.clone();
        for at in 1..shuffled.len() {
            shuffled.swap(at, at - random(reach.min(at + 1)));
        }
        for event in shuffled {
            let id = event.id();
            let before = dee.servers[&server].latest;
            dee.ingest(server, Checked::all(vec![event]), false).unwrap();
            let data = dee.servers.get_mut(&server).unwrap();
            let late = data.events.place(&id).filter(|place| *place < before);
            slotted_in += usize::from(late.is_some_and(|place| data.fits_in(place)));
            let kept = data.state.clone();
            data.rebuild(server);
            assert_eq!(data.state, kept);
        }
        assert_eq!(dee.server(&server), ada.server(&server));
        assert_eq!(dee.vector(&server), ada.vector(&server));
    }
    assert!(slotted_in > 100, "only {slotted_in} took the quick way");
}

#[test]
fn a_setting_just_changed_is_the_one_read() {
    let (dir, node) = person("Ada");
    assert_eq!(node.setting("theme"), None);
    node.set_setting("theme", "light").unwrap();
    assert_eq!(node.setting("theme").as_deref(), Some("light"));
    node.set_setting("theme", "dark").unwrap();
    assert_eq!(node.setting("theme").as_deref(), Some("dark"));
    drop(node);
    assert_eq!(Node::open(dir.path()).unwrap().setting("theme").as_deref(), Some("dark"));
}

#[test]
fn emoji_reach_everyone_and_stay_with_whoever_equips_them() {
    let (_a, mut ada, b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    assert!(bo.add_asset(server, AssetKind::Emoji, "crow", b"crow").is_err(), "only admins add them");
    assert!(ada.add_asset(server, AssetKind::Emoji, "a crow", b"crow").is_err());
    let added = ada.add_asset(server, AssetKind::Emoji, "crow", b"crow").unwrap();
    assert!(ada.add_asset(server, AssetKind::Emoji, "CROW", b"other").is_err(), "the name is taken");
    ada.add_asset(server, AssetKind::Sound, "crow", b"caw").unwrap();
    both(&mut ada, &mut bo, server);
    let crow = Custom::from(bo.server(&server).unwrap().assets_of(AssetKind::Emoji).next().unwrap());
    // It cannot be equipped before it is here.
    assert!(bo.toggle_equipped(&crow).is_err());
    let missing = bo.missing_pictures();
    assert_eq!(missing.len(), 2);
    assert!(missing.iter().all(|(id, holders)| holders == &[ada.me()] && ada.may_have_picture(&bo.me(), id)));
    bo.add_picture(b"crow").unwrap();
    bo.toggle_equipped(&crow).unwrap();
    // Taken off the server, it still shows where it was used, and is still Bo's to use.
    let said = bo.post(server, channel, &format!("look {crow}"), None).unwrap().id();
    bo.toggle_reaction(server, said, &crow.to_string()).unwrap();
    ada.remove_asset(server, added.id()).unwrap();
    both(&mut ada, &mut bo, server);
    assert_eq!(ada.server(&server).unwrap().assets.len(), 1);
    assert!(ada.may_have_picture(&bo.me(), &crow.file));
    let elsewhere = bo.create_server("Mine").unwrap().0;
    bo.leave(server).unwrap();
    drop(bo);
    let mut bo = Node::open(b.path()).unwrap();
    assert_eq!((bo.equipped(), bo.picture(&crow.file)), (vec![crow.clone()], Some(b"crow".to_vec())));
    let mine = general(&bo, elsewhere);
    bo.post(elsewhere, mine, &crow.to_string(), None).unwrap();
    bo.toggle_equipped(&crow).unwrap();
    assert_eq!(bo.equipped(), []);
}

#[test]
fn plans_are_changed_by_whoever_made_them() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let hour = 60 * 60 * 1000;
    let plan = |name: &str, starts| Gathering {
        name: name.into(),
        about: String::new(),
        starts,
        ends: starts + hour,
        channel: None,
    };
    let soon = now_ms() + hour;
    assert!(bo.schedule(server, None, plan("Long gone", 1000)).is_err());
    assert!(bo.schedule(server, None, plan(" ", soon)).is_err());
    let film = bo.schedule(server, None, plan("Film night", soon)).unwrap().id();
    let game = ada.schedule(server, None, plan("Games", soon)).unwrap().id();
    both(&mut ada, &mut bo, server);
    assert!(bo.schedule(server, Some(game), plan("Mine now", soon)).is_err());
    assert!(bo.call_off(server, game).is_err());
    // An admin may.
    ada.schedule(server, Some(film), plan("Film evening", soon + hour)).unwrap();
    ada.attend(server, film, true).unwrap();
    bo.attend(server, film, false).unwrap();
    both(&mut ada, &mut bo, server);
    assert_eq!(ada.server(&server), bo.server(&server));
    let film = bo.server(&server).unwrap().scheduled.iter().find(|one| one.id == film).unwrap().clone();
    assert_eq!((film.plan.name.as_str(), film.by, film.going), ("Film evening", bo.me(), BTreeSet::from([ada.me()])));
    ada.call_off(server, game).unwrap();
    assert!(ada.attend(server, game, true).is_err());
}

#[test]
fn automod_decides_the_same_on_every_copy() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let rules = AutoMod { words: vec!["rude".into()], no_flooding: true, ..Default::default() };
    assert!(bo.set_automod(server, rules.clone()).is_err(), "only admins");
    // Bo has not heard of the rules yet, so his copy lets him say it.
    ada.set_automod(server, rules).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    bo.post(server, channel, "how rude", None).unwrap();
    let kept = bo.post(server, channel, "how nice", None).unwrap().id();
    both(&mut ada, &mut bo, server);
    let said = |node: &Node| {
        node.server(&server).unwrap().messages(&channel).iter().map(|m| m.text.clone()).collect::<Vec<_>>()
    };
    assert_eq!((said(&ada), said(&bo)), (vec!["how nice".to_owned()], vec!["how nice".to_owned()]));
    assert!(bo.edit(server, kept, "RUDE!").is_err());
    ada.post(server, channel, "rude is a word I may use", None).unwrap();
    // Bo sends as fast as he may, and one more.
    let sent = (0..20).map_while(|n| bo.post(server, channel, &n.to_string(), None).ok()).collect::<Vec<_>>();
    assert!((6..=8).contains(&sent.len()), "{} got through", sent.len());
    // They arrive one by one and backwards.
    for event in sent.into_iter().rev() {
        ada.ingest(server, Checked::all(vec![event]), false).unwrap();
    }
    both(&mut ada, &mut bo, server);
    assert_eq!(ada.server(&server), bo.server(&server));
}

/// Hands over what `from` has for `to`, and brings back the thanks. Returns how many letters went.
fn hand_over(from: &mut Node, to: &mut Node, online: &[Key]) -> usize {
    let online = online.iter().copied().collect();
    let letters = from.letters_for(&to.me(), &online, &BTreeSet::new());
    let count = letters.len();
    let letters = CheckedLetters::new(letters.into_iter().map(|(_, letter)| letter).collect());
    let (got, _) = to.take_letters(from.me(), letters).unwrap();
    from.letters_arrived(&to.me(), &got).unwrap();
    count
}

fn said_in(node: &Node, talk: TalkId) -> Vec<String> {
    node.server(&talk).map_or_else(Vec::new, |s| s.messages(&talk).iter().map(|m| m.text.clone()).collect())
}

#[test]
fn a_friend_holds_a_message_they_cannot_read() {
    let (a_dir, mut ada, _b, mut bo, server) = two_members();
    let (h_dir, mut hal) = person("Hal");
    let invite = ada.invite(server, DAY).unwrap();
    hal.join(invite).unwrap();
    both(&mut ada, &mut hal, server);
    both(&mut ada, &mut bo, server);
    let (a, b, h) = (ada.me(), bo.me(), hal.me());
    let talk = ada.open_talk(b).unwrap();
    ada.post(talk, talk, "meet at the old oak", None).unwrap();
    assert_eq!(ada.delivery(&talk), Delivery { waiting: vec![b], mailed: vec![], holders: 0 });
    // Bo is away. Hal is here, and takes a copy.
    assert_eq!(hand_over(&mut ada, &mut hal, &[h]), 2);
    assert_eq!(ada.delivery(&talk), Delivery { waiting: vec![b], mailed: vec![], holders: 1 });
    assert_eq!(hand_over(&mut ada, &mut hal, &[h]), 0, "once is enough");
    assert!(hal.talks().is_empty() && said_in(&hal, talk).is_empty());
    for file in std::fs::read_dir(h_dir.path()).unwrap().flatten() {
        // The lock is held, and has nothing in it.
        let bytes = std::fs::read(file.path()).unwrap_or_default();
        assert!(!bytes.windows(7).any(|part| part == b"old oak"), "{:?}", file.path());
    }
    // Ada goes. Hal starts again, meets Bo, and hands it over.
    drop(hal);
    let mut hal = Node::open(h_dir.path()).unwrap();
    assert_eq!(hand_over(&mut hal, &mut bo, &[b]), 2);
    assert_eq!(said_in(&bo, talk), ["meet at the old oak"]);
    assert!(hal.talks.held.is_empty() && hal.talks.owed.is_empty());
    let id = bo.server(&talk).unwrap().messages(&talk)[0].id;
    bo.post(talk, talk, "on my way", Some(id)).unwrap();
    bo.toggle_reaction(talk, id, "👍").unwrap();
    // They meet. Ada hands it over once more, as nobody told her.
    assert_eq!(hand_over(&mut ada, &mut bo, &[a, b]), 2);
    assert_eq!(hand_over(&mut bo, &mut ada, &[a, b]), 2);
    assert_eq!((ada.delivery(&talk), bo.delivery(&talk)), Default::default());
    assert_eq!(ada.server(&talk), bo.server(&talk));
    assert_eq!(ada.server(&talk).unwrap().name_of(&b), "Bo");
    drop(ada);
    let ada = Node::open(a_dir.path()).unwrap();
    assert_eq!(ada.server(&talk), bo.server(&talk));
    assert_eq!(said_in(&ada, talk), ["meet at the old oak", "on my way"]);
}

#[test]
fn strangers_cannot_write_and_nobody_can_be_made_to_hold_for_strangers() {
    let (_a, mut ada, _b, mut bo, _server) = two_members();
    let (_e, eve) = person("Eve");
    let people = BTreeSet::from([eve.me(), ada.me()]);
    let start = Talk::start(&eve.secret, &people, crate::talk::TalkKind::Pair).unwrap();
    let letter =
        |event: &SignedEvent, to: Key| CheckedLetters::new(vec![Letter { event: event.clone(), to: vec![to] }]);
    // From Eve, whom nobody knows, and then through Bo, whom Ada does.
    assert_eq!(ada.take_letters(eve.me(), letter(&start.event, ada.me())).unwrap(), (vec![], false));
    assert_eq!(ada.take_letters(bo.me(), letter(&start.event, ada.me())).unwrap(), (vec![start.id], false));
    assert_eq!(ada.take_letters(bo.me(), letter(&start.event, eve.me())).unwrap(), (vec![], false));
    assert!(ada.talks().is_empty() && ada.talks.held.is_empty());
    assert!(bo.open_talk(eve.me()).is_err());
    // Server things cannot be done in a talk.
    let talk = ada.open_talk(bo.me()).unwrap();
    assert!(ada.create_channel(talk, "more").is_err() && ada.invite(talk, DAY).is_err() && ada.leave(talk).is_err());
}

#[test]
fn someone_back_from_a_backup_gets_their_talks_again() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let online = [ada.me(), bo.me()];
    let talk = ada.open_talk(bo.me()).unwrap();
    ada.post(talk, talk, "one", None).unwrap();
    hand_over(&mut ada, &mut bo, &online);
    bo.post(talk, talk, "two", None).unwrap();
    hand_over(&mut bo, &mut ada, &online);
    // Nothing is lost, so nothing is sent again.
    ada.check_counts(&bo.me(), &bo.talk_counts(&ada.me())).unwrap();
    assert_eq!(hand_over(&mut ada, &mut bo, &online), 0);
    let backup = bo.backup();
    drop(bo);
    let (_b2, mut bo) = person("Someone");
    bo.restore(&backup).unwrap();
    bo.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut bo, server);
    ada.check_counts(&bo.me(), &bo.talk_counts(&ada.me())).unwrap();
    assert_eq!(hand_over(&mut ada, &mut bo, &online), 3);
    assert_eq!(said_in(&bo, talk), ["one", "two"]);
}

#[test]
fn groups_and_notes() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut cy, server);
    both(&mut ada, &mut bo, server);
    let online = [ada.me(), bo.me(), cy.me()];
    let notes = ada.open_talk(ada.me()).unwrap();
    ada.post(notes, notes, "buy milk", None).unwrap();
    assert!(ada.talks.owed.is_empty() && said_in(&ada, notes) == ["buy milk"]);
    let group = ada.start_group("Trip", &[bo.me()], Some(server)).unwrap();
    ada.post(group, group, "before", None).unwrap();
    hand_over(&mut ada, &mut bo, &online);
    let there = bo.talk(&group).unwrap();
    assert_eq!((there.name(), there.home(), there.is_pair()), (Some("Trip"), Some(server), false));
    // Bo brings in Cy, who gets it all from Bo but cannot read what came before.
    bo.add_to_group(group, &[cy.me()]).unwrap();
    bo.post(group, group, "welcome", None).unwrap();
    hand_over(&mut bo, &mut cy, &online);
    assert_eq!((said_in(&cy, group), cy.talk(&group).unwrap().name()), (vec!["welcome".to_owned()], Some("Trip")));
    // Ada hears of it from Cy: anyone in a group passes on what is said there.
    hand_over(&mut cy, &mut ada, &online);
    assert_eq!(said_in(&ada, group), ["before", "welcome"]);
    bo.leave_group(group).unwrap();
    hand_over(&mut bo, &mut ada, &online);
    ada.post(group, group, "without Bo", None).unwrap();
    hand_over(&mut ada, &mut bo, &online);
    hand_over(&mut ada, &mut cy, &online);
    assert!(!bo.talks().contains(&group));
    assert_eq!(said_in(&bo, group), ["before", "welcome"]);
    assert_eq!(said_in(&cy, group), ["welcome", "without Bo"]);
}

const CODE: TicketProof = [7; 16];

/// Two people who have never met, the second with a friend code.
fn two_strangers() -> (TempDir, Node, TempDir, Node) {
    let ((ad, ada), (bd, mut bo)) = (person("Ada"), person("Bo"));
    bo.set_friend_code(&FriendCode { text: "Earlybird/@KJEvSVbhk".into(), proof: CODE }).unwrap();
    (ad, ada, bd, bo)
}

/// What a connection does: each says how things stand, and answers the other. Returns the news on both sides.
fn meet(a: &mut Node, b: &mut Node) -> (Vec<FriendNews>, Vec<FriendNews>) {
    let (at_a, at_b) = (a.me(), b.me());
    let mut on_way: Vec<(bool, Friending)> = Vec::new();
    on_way.extend(a.friend_news_for(&at_b).map(|said| (true, said)));
    on_way.extend(b.friend_news_for(&at_a).map(|said| (false, said)));
    let (mut news, mut said_in_all) = ((Vec::new(), Vec::new()), 0);
    while let Some((to_b, said)) = on_way.pop() {
        said_in_all += 1;
        assert!(said_in_all < 10, "they never stop");
        let result = if to_b { b.take_friending(at_a, said) } else { a.take_friending(at_b, said) }.unwrap();
        if to_b { &mut news.1 } else { &mut news.0 }.extend(result.news);
        on_way.extend(result.reply.map(|reply| (!to_b, reply)));
    }
    news
}

#[test]
fn friends_need_no_server() {
    let (_a, mut ada, b, mut bo) = two_strangers();
    let (at_ada, at_bo) = (ada.me(), bo.me());
    let photo = ada.add_picture(b"a photo").unwrap();
    let banner = ada.add_picture(b"a banner").unwrap();
    ada.set_my_pictures(Pictures { photo: Some(photo), banner: Some(banner) }).unwrap();
    assert!(ada.ask_friend(at_ada, "Ada", Some(CODE), "").is_err());
    assert!(ada.ask_friend(at_bo, "Bo", None, "").is_err(), "a code is needed");

    ada.ask_friend(at_bo, "Bo", Some(CODE), " hi,\nit is me ").unwrap();
    assert!(ada.to_reach().contains(&at_bo) && ada.contacts().is_empty() && !ada.is_unused());
    assert_eq!(meet(&mut ada, &mut bo), (vec![], vec![FriendNews::Asked]));
    assert_eq!(meet(&mut ada, &mut bo), (vec![], vec![]), "asking again is no news");
    let asking = bo.friend(&at_ada).unwrap();
    assert_eq!((asking.look.name.as_str(), asking.words.as_str()), ("Ada", "hi, it is me"));
    assert_eq!(bo.missing_pictures(), [(photo, vec![at_ada])], "only the photo until they are friends");
    assert!(ada.may_have_picture(&at_bo, &photo));
    assert!(bo.open_talk(at_ada).is_err() && ada.open_talk(at_bo).is_err());

    bo.answer_friend(at_ada, true).unwrap();
    drop(bo);
    let mut bo = Node::open(b.path()).unwrap();
    assert_eq!(meet(&mut ada, &mut bo), (vec![FriendNews::Accepted], vec![]));
    assert!(ada.is_friend(&at_bo) && bo.is_friend(&at_ada));
    assert!(bo.missing_pictures().iter().any(|(id, holders)| *id == banner && holders == &[at_ada]));
    let talk = ada.open_talk(at_bo).unwrap();
    ada.post(talk, talk, "hello", None).unwrap();
    hand_over(&mut ada, &mut bo, &[]);
    assert_eq!(said_in(&bo, talk), ["hello"]);
    assert_eq!(bo.server(&talk).unwrap().name_of(&at_ada), "Ada");

    // New looks are passed on.
    ada.set_display_name("Ada L").unwrap();
    meet(&mut ada, &mut bo);
    assert_eq!(bo.friend(&at_ada).unwrap().look.name, "Ada L");

    bo.end_friendship(at_ada).unwrap();
    assert!(bo.friend(&at_ada).is_none() && ada.is_friend(&at_bo));
    meet(&mut ada, &mut bo);
    assert!(ada.friend(&at_bo).is_none());
    assert_eq!(meet(&mut ada, &mut bo), (vec![], vec![]));
    // They can ask again.
    ada.ask_friend(at_bo, "Bo", Some(CODE), "").unwrap();
    assert_eq!(meet(&mut ada, &mut bo), (vec![], vec![FriendNews::Asked]));
}

#[test]
fn only_who_knows_the_code_or_shares_a_server_can_ask() {
    let (_a, mut ada, _b, mut bo) = two_strangers();
    let (at_ada, at_bo) = (ada.me(), bo.me());
    ada.ask_friend(at_bo, "Bo", Some([8; 16]), "").unwrap();
    assert_eq!(meet(&mut ada, &mut bo), (vec![], vec![]));
    assert!(bo.friend(&at_ada).is_none());
    // Saying that we are friends does not make it so.
    let look = Look { name: "Ada".into(), pictures: Pictures::default() };
    let yes = Friending::Yes { look: look.clone(), pass: [1; 32], shown: Some([2; 32]) };
    let answer = bo.take_friending(at_ada, yes).unwrap();
    assert!(answer.reply == Some(Friending::No) && !answer.changed && bo.friend(&at_ada).is_none());
    // A name that cannot be shown.
    let nameless = Friending::Ask { look: Look::default(), words: String::new(), proof: Some(CODE) };
    assert!(bo.take_friending(at_ada, nameless).is_err());

    // Whoever is ignored hears nothing, and neither do we from them.
    let ask = |words: &str| Friending::Ask { look: look.clone(), words: words.into(), proof: Some(CODE) };
    assert_eq!(bo.take_friending(at_ada, ask("one")).unwrap().news, Some(FriendNews::Asked));
    bo.answer_friend(at_ada, false).unwrap();
    let again = bo.take_friending(at_ada, ask("two")).unwrap();
    assert!(again.news.is_none() && again.reply.is_none());
    assert!(bo.missing_pictures().is_empty() && !bo.to_reach().contains(&at_ada));
    // Not for ever, if we change our mind.
    bo.ask_friend(at_ada, "Ada", None, "").unwrap_err();
    bo.answer_friend(at_ada, true).unwrap();
    assert!(bo.is_friend(&at_ada));

    // At most so many can wait.
    for n in 0..200u8 {
        bo.take_friending([n; 32], ask("")).unwrap();
    }
    let waiting = bo.friends().filter(|friend| friend.standing == Standing::Asking).count();
    assert_eq!(waiting, 100);

    let (_a, mut ada, _b, mut bo, _server) = two_members();
    ada.ask_member(bo.me(), "").unwrap();
    assert_eq!(meet(&mut ada, &mut bo), (vec![], vec![FriendNews::Asked]));
    // Asking back is saying yes.
    bo.ask_member(ada.me(), "").unwrap();
    assert!(bo.is_friend(&ada.me()));
}

#[test]
fn both_asking_settles_it_and_a_request_can_be_taken_back() {
    let (_a, mut ada, _b, mut bo) = two_strangers();
    ada.set_friend_code(&FriendCode { text: String::new(), proof: CODE }).unwrap();
    ada.ask_friend(bo.me(), "Bo", Some(CODE), "").unwrap();
    bo.ask_friend(ada.me(), "Ada", Some(CODE), "").unwrap();
    meet(&mut ada, &mut bo);
    assert!(ada.is_friend(&bo.me()) && bo.is_friend(&ada.me()));

    let (_a, mut ada, _b, mut bo) = two_strangers();
    ada.ask_friend(bo.me(), "Bo", Some(CODE), "").unwrap();
    meet(&mut ada, &mut bo);
    ada.end_friendship(bo.me()).unwrap();
    meet(&mut ada, &mut bo);
    assert!(bo.friend(&ada.me()).is_none());
}

#[test]
fn friends_know_each_other_again_after_a_restored_backup() {
    let (_a, mut ada, _b, mut bo) = two_strangers();
    ada.ask_friend(bo.me(), "Bo", Some(CODE), "").unwrap();
    meet(&mut ada, &mut bo);
    bo.answer_friend(ada.me(), true).unwrap();
    meet(&mut ada, &mut bo);
    let backup = bo.backup();
    drop(bo);
    let (_n, mut bo) = person("New");
    bo.set_friend_code(&FriendCode { text: String::new(), proof: CODE }).unwrap();
    bo.restore(&backup).unwrap();
    assert!(bo.friend_code().is_none() && bo.friends().next().is_none());
    assert_eq!(meet(&mut ada, &mut bo), (vec![], vec![]));
    assert!(bo.is_friend(&ada.me()) && ada.is_friend(&bo.me()));
    // Each has the other's pass again, so it works the other way round as well.
    let backup = ada.backup();
    let (_m, mut ada) = person("New");
    ada.restore(&backup).unwrap();
    meet(&mut ada, &mut bo);
    assert!(ada.is_friend(&bo.me()) && bo.is_friend(&ada.me()));
}

fn role(name: &str, powers: &[Power]) -> RoleInfo {
    let mut info = RoleInfo::new(name, 0x3BA55D);
    powers.iter().for_each(|power| info.allow(*power, true));
    info
}

#[test]
fn a_role_gives_powers_for_as_long_as_it_lasts() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let general = ada.server(&server).unwrap().channels[0].id;
    let helper = ada.set_role(server, None, role("helper", &[Power::Channels, Power::Messages])).unwrap().id();
    let theirs = ada.post(server, general, "spam", None).unwrap().id();
    sync(&ada, &mut bo, server);
    assert!(bo.create_channel(server, "mine").is_err() && bo.delete(server, theirs).is_err());
    assert!(bo.set_role(server, None, role("king", &[])).is_err());
    assert!(bo.give_role(server, helper, bo.me(), None).is_err(), "nobody can help themselves");

    ada.give_role(server, helper, bo.me(), Some(now_ms() + 700)).unwrap();
    sync(&ada, &mut bo, server);
    let state = bo.server(&server).unwrap();
    assert_eq!(state.roles_of(&bo.me(), now_ms()).map(|r| r.info.name.as_str()).collect::<Vec<_>>(), ["helper"]);
    let made = bo.create_channel(server, "mine").unwrap().id();
    bo.delete(server, theirs).unwrap();
    assert!(bo.add_asset(server, AssetKind::Emoji, "wave", b"x").is_err(), "not all powers");
    std::thread::sleep(std::time::Duration::from_millis(750));
    assert!(bo.create_channel(server, "more").is_err() && bo.rename_channel(server, made, "other").is_err());

    // What was done while it lasted stands, on every copy and after a replay.
    sync(&bo, &mut ada, server);
    assert!(ada.server(&server).unwrap().channel(&made).is_some());
    assert!(ada.server(&server).unwrap().message(&theirs).is_none());
    assert_eq!(ada.server(&server), bo.server(&server));
    assert!(ada.give_role(server, helper, bo.me(), Some(5)).is_err(), "over before it starts");
}

#[test]
fn whoever_looks_after_roles_hands_out_no_more_than_they_have() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut cy, server);
    let keeper = ada.set_role(server, None, role("keeper", &[Power::Roles, Power::Messages])).unwrap().id();
    let guard = ada.set_role(server, None, role("guard", &[Power::People])).unwrap().id();
    ada.give_role(server, keeper, bo.me(), None).unwrap();
    sync(&ada, &mut bo, server);

    let sheep = bo.set_role(server, None, role("sheep", &[Power::Messages])).unwrap().id();
    bo.give_role(server, sheep, cy.me(), None).unwrap();
    bo.order_roles(server, vec![sheep, keeper, guard]).unwrap();
    // Not a role that allows more, neither made, nor made out of another, nor handed out, changed or removed.
    let stronger = role("wolf", &[Power::People]);
    assert!(
        bo.set_role(server, None, stronger.clone()).is_err() && bo.set_role(server, Some(sheep), stronger).is_err()
    );
    assert!(bo.set_role(server, Some(guard), role("guard", &[])).is_err() && bo.remove_role(server, guard).is_err());
    assert!(bo.give_role(server, guard, bo.me(), None).is_err() && bo.take_role(server, guard, cy.me()).is_err());
    assert!(bo.set_about(server, "Mine now", "").is_err(), "that is another power");
    let mut unheard_of = role("later", &[]);
    unheard_of.powers = 1 << 31;
    assert!(bo.set_role(server, None, unheard_of).is_err(), "nor one from a version to come");

    sync(&bo, &mut ada, server);
    assert_eq!(ada.server(&server), bo.server(&server));
    both(&mut ada, &mut cy, server);
    assert!(cy.server(&server).unwrap().may(&cy.me(), Power::Messages, now_ms()));
    assert!(cy.set_role(server, None, role("mine", &[])).is_err(), "having a role is not looking after them");
}

#[test]
fn the_rules_can_be_someones_to_look_after() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let clerk = ada.set_role(server, None, role("clerk", &[Power::Rules])).unwrap().id();
    ada.give_role(server, clerk, bo.me(), None).unwrap();
    sync(&ada, &mut bo, server);
    bo.set_about(server, "Fridays", "Be kind.").unwrap();
    bo.set_automod(server, AutoMod { words: vec!["darn".into()], ..AutoMod::default() }).unwrap();
    assert!(bo.set_role(server, None, role("mine", &[])).is_err());
    sync(&bo, &mut ada, server);
    assert_eq!((ada.server(&server).unwrap().rules.as_str(), ada.server(&server)), ("Be kind.", bo.server(&server)));
}

#[test]
fn a_server_gets_another_name_and_view() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    assert_eq!(ada.server(&server).unwrap().view, None);
    ada.rename_server(server, "  Film night  ").unwrap();
    ada.set_view(server, 3).unwrap();
    for name in ["", "  ", "two\nlines", &"n".repeat(101)] {
        assert!(ada.rename_server(server, name).is_err(), "{name:?}");
    }
    assert!(bo.rename_server(server, "Bo's").is_err() && bo.set_view(server, 1).is_err(), "Bo looks after nothing");

    // Looking after the rules is looking after the name too.
    let clerk = ada.set_role(server, None, role("clerk", &[Power::Rules])).unwrap().id();
    ada.give_role(server, clerk, bo.me(), None).unwrap();
    sync(&ada, &mut bo, server);
    bo.rename_server(server, "Films").unwrap();
    // A number that only a later version knows is kept as it is.
    bo.set_view(server, 200).unwrap();
    both(&mut ada, &mut bo, server);
    let state = ada.server(&server).unwrap();
    assert_eq!((state.name.as_str(), state.view, Some(state)), ("Films", Some(200), bo.server(&server)));

    // It all holds after a restart, and in a server made like this one.
    let archive = Archive::read(&ada.save_server(&server).unwrap()).unwrap();
    let (like, _) = ada.start_like(&archive, "New").unwrap();
    assert_eq!(ada.server(&like).unwrap().view, Some(200));
}

#[test]
fn a_name_that_arrives_late_does_not_undo_a_later_one() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let general = general(&ada, server);
    let events = [
        ada.rename_server(server, "One").unwrap(),
        ada.post(server, general, "called One now", None).unwrap(),
        ada.set_view(server, 1).unwrap(),
        ada.rename_server(server, "Two").unwrap(),
        ada.set_view(server, 2).unwrap(),
        ada.post(server, general, "and Two", None).unwrap(),
    ];
    for event in events.into_iter().rev() {
        bo.ingest(server, Checked::all(vec![event]), true).unwrap();
    }
    both(&mut ada, &mut bo, server);
    let state = bo.server(&server).unwrap();
    assert_eq!((state.name.as_str(), state.view, Some(state)), ("Two", Some(2), ada.server(&server)));
}

#[test]
fn servers_keep_the_order_you_gave_them() {
    let (dir, mut ada) = person("Ada");
    let [climb, films, home] = ["Climb", "Films", "Home"].map(|name| ada.create_server(name).unwrap().0);
    assert_eq!(ada.my_servers(), [climb, films, home], "by name, until one is moved");
    ada.place_server(home, Some(climb)).unwrap();
    assert_eq!(ada.my_servers(), [home, climb, films]);
    ada.place_server(home, Some(home)).unwrap();
    ada.place_server(climb, None).unwrap();
    assert_eq!(ada.my_servers(), [home, films, climb]);
    // Another name does not move it, a new one goes last, and one that is gone leaves no hole.
    ada.rename_server(climb, "A new name").unwrap();
    let (alps, _) = ada.create_server("Alps").unwrap();
    assert_eq!(ada.my_servers(), [home, films, climb, alps]);
    ada.place_server(alps, Some([9; 32])).unwrap();
    assert!(ada.place_server([9; 32], None).is_err());
    drop(ada);
    let ada = Node::open(dir.path()).unwrap();
    assert_eq!(ada.my_servers(), [home, films, climb, alps]);
}

#[test]
fn roles_have_an_order_and_go_with_their_people() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let ids = ["one", "two", "three"].map(|name| ada.set_role(server, None, role(name, &[])).unwrap().id());
    ids.iter().for_each(|id| drop(ada.give_role(server, *id, bo.me(), None).unwrap()));
    ada.order_roles(server, vec![ids[2], ids[0], ids[1]]).unwrap();
    assert!(ada.order_roles(server, vec![ids[2], ids[0]]).is_err());
    ada.set_role(server, Some(ids[0]), role("first", &[])).unwrap();
    ada.remove_role(server, ids[1]).unwrap();
    let names = |node: &Node, who: &Key| -> Vec<String> {
        node.server(&server).unwrap().roles_of(who, now_ms()).map(|role| role.info.name.clone()).collect()
    };
    sync(&ada, &mut bo, server);
    assert_eq!(names(&bo, &bo.me()), ["three", "first"]);
    ada.take_role(server, ids[2], bo.me()).unwrap();
    assert_eq!(names(&ada, &bo.me()), ["first"]);
    ada.remove_member(server, bo.me(), false, "for the test").unwrap();
    assert!(names(&ada, &bo.me()).is_empty());
    let history = ada.removal_history(&server, &bo.me(), &bo.vector(&server)).unwrap();
    bo.ingest(server, Checked::all(history), false).unwrap();
    assert_eq!(bo.server(&server).unwrap().reasons[&bo.me()], "for the test");
    assert!(bo.my_servers().is_empty());
}

#[test]
fn helpers_can_only_remove_plain_members() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut cy, server);
    let guard = ada.set_role(server, None, role("guard", &[Power::People])).unwrap().id();
    ada.give_role(server, guard, bo.me(), None).unwrap();
    sync(&ada, &mut bo, server);
    assert!(bo.remove_member(server, ada.me(), false, "").is_err());
    // Two guards cannot put each other out.
    ada.give_role(server, guard, cy.me(), None).unwrap();
    sync(&ada, &mut bo, server);
    assert!(bo.remove_member(server, cy.me(), false, "").is_err());
    ada.take_role(server, guard, cy.me()).unwrap();
    sync(&ada, &mut bo, server);
    bo.remove_member(server, cy.me(), true, "").unwrap();
    bo.unban(server, cy.me()).unwrap();
    sync(&bo, &mut ada, server);
    assert_eq!(ada.server(&server), bo.server(&server));
}

#[test]
fn there_can_be_several_owners_but_never_none() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    assert!(ada.leave(server).is_err() && ada.set_owner(server, ada.me(), false).is_err());
    ada.set_owner(server, bo.me(), true).unwrap();
    sync(&ada, &mut bo, server);
    assert!(bo.set_admin(server, ada.me(), false).is_err() && bo.remove_member(server, ada.me(), false, "").is_err());
    ada.leave(server).unwrap();
    sync(&ada, &mut bo, server);
    assert_eq!(bo.server(&server).unwrap().rank_of(&bo.me()), Some(Rank::Owner));
    assert!(bo.leave(server).is_err());
}

#[test]
fn channels_can_be_renamed_and_removed() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let general = ada.server(&server).unwrap().channels[0].id;
    assert!(ada.remove_channel(server, general).is_err(), "the last text channel stays");
    let extra = ada.create_channel(server, "extra").unwrap().id();
    let root = ada.post(server, extra, "a question", None).unwrap().id();
    let thread = ada.open_thread(server, root, "answers").unwrap().id();
    let answer = ada.post(server, thread, "an answer", None).unwrap().id();
    assert!(ada.open_thread(server, root, "again").is_err() && ada.open_thread(server, answer, "deeper").is_err());
    assert_eq!(ada.server(&server).unwrap().thread_of(&root).unwrap().from, Some((extra, root)));
    assert!(ada.rename_channel(server, extra, "General").is_err());
    ada.rename_channel(server, extra, "side").unwrap();
    sync(&ada, &mut bo, server);
    assert_eq!(bo.server(&server).unwrap().messages(&thread).len(), 1);
    ada.remove_channel(server, extra).unwrap();
    sync(&ada, &mut bo, server);
    let state = bo.server(&server).unwrap();
    assert!(state.channel(&extra).is_none() && state.channel(&thread).is_none());
    assert!(state.message(&root).is_none() && state.message(&answer).is_none());
    assert!(bo.post(server, extra, "too late", None).is_err());
}

#[test]
fn a_channel_for_an_event_is_open_while_it_goes_on() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let plan = |starts: u64, ends: u64| Gathering {
        name: "Film night".into(),
        about: String::new(),
        starts,
        ends,
        channel: None,
    };
    const HOUR: u64 = 60 * 60 * 1000;
    let now = now_ms();
    let film = ada.schedule(server, None, plan(now + HOUR, now + 2 * HOUR)).unwrap().id();
    sync(&ada, &mut bo, server);
    assert!(bo.open_for(server, film, "film", false).is_err(), "not theirs to change");
    let channel = ada.open_for(server, film, "film", false).unwrap().id();
    assert!(ada.open_for(server, film, "another", false).is_err());
    sync(&ada, &mut bo, server);
    assert_eq!(bo.server(&server).unwrap().scheduled[0].plan.channel, Some(channel));
    assert!(bo.post(server, channel, "early", None).is_err());
    ada.schedule(server, Some(film), Gathering { channel: Some(channel), ..plan(now - HOUR, now + HOUR) }).unwrap();
    sync(&ada, &mut bo, server);
    bo.post(server, channel, "popcorn", None).unwrap();
    sync(&bo, &mut ada, server);
    assert_eq!(ada.server(&server).unwrap().messages(&channel).len(), 1);
    ada.call_off(server, film).unwrap();
    assert!(ada.post(server, channel, "over", None).is_err());
    assert_eq!(ada.server(&server).unwrap().messages(&channel).len(), 1);
}

#[test]
fn one_message_can_answer_several() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let general = ada.server(&server).unwrap().channels[0].id;
    let asked: Vec<EventId> = (0..6).map(|n| ada.post(server, general, &n.to_string(), None).unwrap().id()).collect();
    assert!(ada.answer(server, general, "yes to all", &asked).is_err());
    let answer = ada.answer(server, general, "yes to these", &asked[..3]).unwrap().id();
    sync(&ada, &mut bo, server);
    assert_eq!(bo.server(&server).unwrap().message(&answer).unwrap().replies, asked[..3]);
    let talk = ada.open_talk(bo.me()).unwrap();
    let said: Vec<EventId> = (0..2).map(|n| ada.post(talk, talk, &n.to_string(), None).unwrap().id()).collect();
    ada.answer(talk, talk, "both", &said).unwrap();
}

#[test]
fn a_private_channel_follows_its_role() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    both(&mut ada, &mut cy, server);
    let crew = ada.set_role(server, None, role("crew", &[])).unwrap().id();
    ada.give_role(server, crew, bo.me(), None).unwrap();
    sync(&ada, &mut bo, server);
    sync(&ada, &mut cy, server);
    assert!(bo.start_channel(server, "secret", vec![crew]).is_err(), "not without the power");
    let channel = ada.start_channel(server, "crew-only", vec![crew]).unwrap();
    ada.post(channel, channel, "only for the crew", None).unwrap();
    hand_over(&mut ada, &mut bo, &[]);
    hand_over(&mut ada, &mut cy, &[]);
    assert_eq!(said_in(&bo, channel), ["only for the crew"]);
    assert_eq!(
        (bo.talk(&channel).unwrap().name(), bo.talk(&channel).unwrap().home()),
        (Some("crew-only"), Some(server))
    );
    assert!(cy.talks().is_empty() && cy.talk(&channel).is_none());
    assert!(bo.leave_group(channel).is_err() && ada.add_to_group(channel, &[cy.me()]).is_err());
    assert!(!ada.tend_channels().unwrap());

    // Cy is given the role, and reads what is said from then on. Bo loses it, and reads no more.
    ada.give_role(server, crew, cy.me(), None).unwrap();
    ada.take_role(server, crew, bo.me()).unwrap();
    assert!(ada.tend_channels().unwrap() && !ada.tend_channels().unwrap());
    ada.post(channel, channel, "welcome Cy", None).unwrap();
    sync(&ada, &mut bo, server);
    sync(&ada, &mut cy, server);
    hand_over(&mut ada, &mut bo, &[]);
    hand_over(&mut ada, &mut cy, &[]);
    assert_eq!(said_in(&cy, channel), ["welcome Cy"]);
    assert_eq!(cy.talk(&channel).unwrap().name(), Some("crew-only"));
    assert!(bo.talks().is_empty() && said_in(&bo, channel) == ["only for the crew"]);
    assert!(bo.post(channel, channel, "still here?", None).is_err());

    // Someone in it sees to it before saying anything, with no admin around.
    ada.give_role(server, crew, bo.me(), None).unwrap();
    sync(&ada, &mut cy, server);
    sync(&ada, &mut bo, server);
    cy.post(channel, channel, "hi Bo", None).unwrap();
    hand_over(&mut cy, &mut bo, &[]);
    assert_eq!(said_in(&bo, channel), ["only for the crew", "hi Bo"]);

    hand_over(&mut cy, &mut ada, &[]);
    ada.close_channel(channel).unwrap();
    hand_over(&mut ada, &mut bo, &[]);
    assert!(ada.talks().is_empty() && bo.talks().is_empty());
}

#[test]
fn a_server_can_be_looked_at_before_joining() {
    let (_a, mut ada) = person("Ada");
    let (server, _) = ada.create_server("Friends").unwrap();
    let general = general(&ada, server);
    ada.post(server, general, "come in", None).unwrap();
    let (bo_dir, mut bo) = person("Bo");
    bo.join(ada.invite(server, DAY).unwrap()).unwrap();
    bo.look(server).unwrap();
    assert!(bo.looking_at(&server).is_none(), "nothing has arrived yet");
    sync(&ada, &mut bo, server);
    drop(bo);
    let mut bo = Node::open(bo_dir.path()).unwrap();
    assert_eq!(bo.looking_at(&server).unwrap().messages(&general)[0].text, "come in");
    assert!(bo.my_servers().is_empty() && bo.post(server, general, "hi", None).is_err());
    let ours = bo.enter(server).unwrap();
    assert!(bo.my_servers() == [server] && bo.looking_at(&server).is_none());
    ada.ingest(server, Checked::all(ours), false).unwrap();
    assert_eq!(ada.server(&server).unwrap().members.len(), 2);

    // Someone who only looked leaves no trace, here or there.
    let (cy_dir, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    cy.look(server).unwrap();
    sync(&ada, &mut cy, server);
    cy.cancel_join(server).unwrap();
    assert!(cy.server(&server).is_none() && cy.is_unused());
    drop(cy);
    assert!(Node::open(cy_dir.path()).unwrap().server(&server).is_none());
}

#[test]
fn nobody_joins_without_seeing_the_rules() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    assert!(bo.set_about(server, "", "none").is_err());
    ada.set_about(server, "Friends of Ada", "Be kind.").unwrap();
    both(&mut ada, &mut bo, server);
    let (_c, mut cy) = person("Cy");
    cy.join(ada.invite(server, DAY).unwrap()).unwrap();
    sync(&ada, &mut cy, server);
    assert!(cy.my_servers().is_empty());
    assert_eq!(cy.looking_at(&server).unwrap().rules, "Be kind.");
    cy.enter(server).unwrap();
    assert_eq!(cy.my_servers(), [server]);
}

#[test]
fn a_saved_server_comes_back_with_everything() {
    let (_a, mut ada, _b, mut bo, server) = two_members();
    let general = general(&ada, server);
    ada.add_asset(server, AssetKind::Emoji, "wave", b"a wave").unwrap();
    ada.post(server, general, "one\ntwo", None).unwrap();
    both(&mut ada, &mut bo, server);
    bo.add_picture(b"a wave").unwrap();
    bo.post(server, general, "three", None).unwrap();
    let file = bo.save_server(&server).unwrap();
    assert!(bo.write_out(&server, |_| "then".into()).unwrap().contains("[then] Ada: one\n    two\n[then] Bo: three"));
    // Bo says one more thing, which Ada gets and the file does not have.
    both(&mut ada, &mut bo, server);
    bo.post(server, general, "four", None).unwrap();
    both(&mut ada, &mut bo, server);

    // Bo's PC is gone. The new one has the identity and the file.
    let dir = TempDir::new().unwrap();
    let mut again = Node::open(dir.path()).unwrap();
    again.restore(&bo.backup()).unwrap();
    assert!(Archive::read(b"something else").is_err());
    let mut broken = file.clone();
    let at = broken.windows(5).position(|part| part == b"three").unwrap();
    broken[at] = b'T';
    assert!(Archive::read(&broken).is_err());
    assert_eq!(again.bring_back(Archive::read(&file).unwrap()).unwrap(), server);
    assert_eq!(texts(&again, server), ["one\ntwo", "three"]);
    assert_eq!(again.picture(&picture_id(b"a wave")).unwrap(), b"a wave");
    assert!(again.is_catching_up(&server) && again.post(server, general, "five", None).is_err());
    drop(again);
    let mut again = Node::open(dir.path()).unwrap();
    assert!(!again.heard_count(&server, &ada.vector(&server)).unwrap(), "Ada has more of Bo's");
    both(&mut ada, &mut again, server);
    assert!(!again.is_catching_up(&server), "nothing more to wait for");
    again.post(server, general, "five", None).unwrap();
    both(&mut ada, &mut again, server);
    assert_eq!(texts(&ada, server), ["one\ntwo", "three", "four", "five"]);
    assert_eq!(ada.server(&server), again.server(&server));

    // Someone who was never there cannot have it, but can start one like it.
    let (_c, mut cy) = person("Cy");
    let archive = || Archive::read(&file).unwrap();
    assert!(cy.bring_back(archive()).is_err() && cy.my_servers().is_empty());
    let (like, _) = cy.start_like(&archive(), "Ours").unwrap();
    let state = cy.server(&like).unwrap();
    assert_eq!((state.name.as_str(), state.assets.len(), state.members.len()), ("Ours", 1, 1));
    assert!(state.messages(&state.channels[0].id).is_empty() && like != server);
}

#[test]
fn a_new_server_like_another_has_the_same_channels_and_roles() {
    let (_a, mut ada) = person("Ada");
    let (server, _) = ada.create_server("Old").unwrap();
    let general = general(&ada, server);
    ada.create_channel(server, "news").unwrap();
    ada.remove_channel(server, general).unwrap();
    ada.set_role(server, None, role("crew", &[Power::Events])).unwrap();
    ada.set_about(server, "about", "rules").unwrap();
    let archive = Archive::read(&ada.save_server(&server).unwrap()).unwrap();
    let (like, _) = ada.start_like(&archive, "New").unwrap();
    let (old, new) = (ada.server(&server).unwrap(), ada.server(&like).unwrap());
    let names = |s: &ServerState| -> Vec<String> { s.channels.iter().map(|c| c.name.clone()).collect() };
    assert_eq!((names(new), names(old)), (vec!["Lounge".into(), "news".into()], vec!["Lounge".into(), "news".into()]));
    assert!(new.roles[0].info == old.roles[0].info && new.rules == "rules" && new.about == "about");
}
