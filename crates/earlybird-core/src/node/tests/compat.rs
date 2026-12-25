//! What a release left on people's computers opens in every later one, and shows the same. The people in these samples do
//! not exist, and their keys are in the clear so that they open on any computer.
//!
//! Once the version number is raised for a release, `cargo test -p earlybird-core leave_a_sample -- --ignored` adds one.

use std::path::PathBuf;

use super::*;

pub(super) const FILE: &str = "earlybird.db";

pub(super) fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/compat")
}

/// Opens a copy, as opening changes it.
pub(super) fn open_copy(of: &Path) -> (TempDir, Node) {
    let dir = TempDir::new().unwrap();
    std::fs::copy(of, dir.path().join(FILE)).unwrap();
    let node = Node::open(dir.path()).unwrap();
    (dir, node)
}

#[test]
fn a_folder_from_0_1_0_shows_the_same() {
    let (dir, ada) = open_copy(&samples().join("0.1.0").join(FILE));
    let check = |ada: &Node| {
        let server = ada.my_servers()[0];
        let state = ada.server(&server).unwrap();
        assert_eq!((ada.display_name().as_deref(), state.name.as_str()), (Some("Ada"), "Friends"));
        assert_eq!(texts(ada, server), ["hello from 0.1.0", "hi Ada", "a typo"]);
        let said = state.messages(&general(ada, server));
        assert_eq!((said[1].replies.as_slice(), said[2].edited), ([said[0].id].as_slice(), true));
        assert!(said[0].reactions.contains_key("👍"));
        let channels: Vec<_> = state.channels.iter().map(|c| (c.name.as_str(), c.kind)).collect();
        let (text, voice) = (ChannelKind::Text, ChannelKind::Voice);
        assert_eq!(channels, [("general", text), ("Lounge", voice), ("news", text), ("Games", voice)]);
        let bo = state.members.keys().find(|key| **key != ada.me()).unwrap();
        assert_eq!((state.name_of(bo).as_str(), state.rank_of(bo)), ("Bo", Some(Rank::Admin)));
        assert_eq!(state.rank_of(&ada.me()), Some(Rank::Owner));
        assert_eq!(ada.setting("members/shown").as_deref(), Some("no"));
    };
    check(&ada);
    drop(ada);
    let mut ada = Node::open(dir.path()).unwrap();
    check(&ada);
    // And it goes on from there.
    let server = ada.my_servers()[0];
    ada.post(server, general(&ada, server), "hello from now", None).unwrap();
}

/// Ada's folder, with some of everything this version keeps.
fn leave(folder: &Path) {
    let (a, mut ada, _b, mut bo, server) = two_members();
    let channel = general(&ada, server);
    let one = ada.post(server, channel, "one", None).unwrap().id();
    let two = ada.post(server, channel, "two", None).unwrap().id();
    ada.answer(server, channel, "to both", &[one, two]).unwrap();
    let thread = ada.open_thread(server, one, "aside").unwrap().id();
    ada.post(server, thread, "in the thread", None).unwrap();
    let crew = ada.set_role(server, None, role("crew", &[Power::Events])).unwrap().id();
    ada.give_role(server, crew, bo.me(), None).unwrap();
    let starts = now_ms() + DAY;
    let plan =
        Gathering { name: "film".into(), about: "bring food".into(), starts, ends: starts + DAY / 24, channel: None };
    let film = ada.schedule(server, None, plan).unwrap().id();
    ada.attend(server, film, true).unwrap();
    ada.open_for(server, film, "film-night", false).unwrap();
    ada.set_automod(server, AutoMod { words: vec!["owl*".into()], ..AutoMod::default() }).unwrap();
    ada.set_about(server, "for friends", "be kind").unwrap();
    ada.add_asset(server, AssetKind::Emoji, "wave", b"a wave").unwrap();
    let photo = ada.add_picture(b"a photo").unwrap();
    ada.set_my_pictures(Pictures { photo: Some(photo), banner: None }).unwrap();
    ada.set_owner(server, bo.me(), true).unwrap();
    sync(&ada, &mut bo, server);

    let talk = ada.open_talk(bo.me()).unwrap();
    ada.post(talk, talk, "just us", None).unwrap();
    let secret = ada.start_channel(server, "crew-only", vec![crew]).unwrap();
    ada.post(secret, secret, "only the crew", None).unwrap();
    hand_over(&mut ada, &mut bo, &[]);
    bo.post(talk, talk, "yes", None).unwrap();
    hand_over(&mut bo, &mut ada, &[]);
    ada.ask_member(bo.me(), "friends?").unwrap();
    meet(&mut ada, &mut bo);
    bo.answer_friend(ada.me(), true).unwrap();
    meet(&mut ada, &mut bo);

    ada.store.set_meta(SECRET_KEY, &ada.secret_key().to_bytes()).unwrap();
    ada.store.show_key().unwrap();
    drop(ada);
    std::fs::create_dir_all(folder).unwrap();
    std::fs::copy(a.path().join(FILE), folder.join(FILE)).unwrap();
}

fn check(ada: &Node) {
    let server = ada.my_servers()[0];
    let state = ada.server(&server).unwrap();
    assert_eq!(texts(ada, server), ["one", "two", "to both"]);
    let said = state.messages(&general(ada, server));
    assert_eq!(said[2].replies, [said[0].id, said[1].id]);
    let thread = state.thread_of(&said[0].id).unwrap();
    assert_eq!((thread.name.as_str(), state.messages(&thread.id)[0].text.as_str()), ("aside", "in the thread"));
    let bo = *state.members.keys().find(|key| **key != ada.me()).unwrap();
    assert_eq!((state.rank_of(&bo), state.may(&bo, Power::Events, now_ms())), (Some(Rank::Owner), true));
    let film = &state.scheduled[0];
    assert_eq!((film.plan.name.as_str(), film.going.contains(&ada.me())), ("film", true));
    assert!(state.channels.iter().any(|c| c.name == "film-night" && c.gathering == Some(film.id)));
    assert_eq!((state.automod.words.as_slice(), state.rules.as_str()), (["owl*".to_owned()].as_slice(), "be kind"));
    assert_eq!((state.assets[0].name.as_str(), ada.picture(&picture_id(b"a wave"))), ("wave", Some(b"a wave".into())));
    assert_eq!(state.pictures_of(&ada.me()).photo, Some(picture_id(b"a photo")));
    let talks: Vec<Vec<String>> = ada.talks().into_iter().map(|id| said_in(ada, id)).collect();
    assert_eq!(talks.len(), 2);
    assert!(talks.contains(&vec!["just us".into(), "yes".into()]) && talks.contains(&vec!["only the crew".into()]));
    assert!(matches!(ada.friend(&bo).unwrap().standing, Standing::Friends { .. }));
}

#[test]
fn folders_from_every_release_since_show_the_same() {
    let now = TempDir::new().unwrap();
    leave(now.path());
    check(&open_copy(&now.path().join(FILE)).1);
    for release in std::fs::read_dir(samples()).unwrap().map(|entry| entry.unwrap()) {
        if release.file_name() != "0.1.0" {
            println!("{}", release.path().display());
            check(&open_copy(&release.path().join(FILE)).1);
        }
    }
}

#[test]
#[ignore = "for a release: adds a file to the repository"]
fn leave_a_sample() {
    let folder = samples().join(env!("CARGO_PKG_VERSION"));
    assert!(!folder.exists(), "that version has one: raise the version first");
    leave(&folder);
}

#[test]
fn a_folder_from_a_later_version_is_left_alone() {
    let (dir, ada) = person("Ada");
    drop(ada);
    let layout = |value: Option<u32>| -> u32 {
        let db = rusqlite::Connection::open(dir.path().join(FILE)).unwrap();
        value.into_iter().for_each(|value| db.pragma_update(None, "user_version", value).unwrap());
        db.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap()
    };
    layout(Some(99));
    assert!(Node::open(dir.path()).err().unwrap().to_string().contains("newer version"));
    assert_eq!(layout(None), 99);
}
