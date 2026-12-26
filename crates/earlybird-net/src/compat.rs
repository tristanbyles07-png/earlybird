//! What copies send each other keeps its shape from one release to the next, or friends on an older one stop hearing us.
//! Something new gets a new kind of message, at the end.
//!
//! Once the version number is raised for a release, `cargo test -p earlybird-net leave_the_messages -- --ignored` writes
//! down how its messages look.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use data_encoding::HEXLOWER;
use earlybird_core::{Bird, Friending, GuestPass, Invite, Letter, Look, Part, Pictures, PutOut, SignedEvent};
use serde::Serialize;

use crate::guest::{GuestSaid, Person, Refusal};
use crate::voice::{Datagram, Mood, Status, VoiceSpot};
use crate::wire::{Frame, Want};

/// One of each, by name.
fn messages() -> BTreeMap<String, String> {
    fn line(name: &str, message: &impl Serialize) -> (String, String) {
        (name.into(), HEXLOWER.encode(&postcard::to_stdvec(message).unwrap()))
    }
    let (server, me, them, channel) = ([1; 32], [2; 32], [3; 32], [4; 32]);
    let event = SignedEvent { bytes: vec![5, 6], sig: vec![7; 64] };
    let invite = Invite { server, issuer: me, issued_ms: 8, expires_ms: 900, nonce: [9; 16], sig: vec![10; 64] };
    let pass =
        GuestPass { server, channel, guest: them, issuer: me, expires_ms: 900, nonce: [9; 16], sig: vec![10; 64] };
    let look = Look { name: "Ada".into(), pictures: Pictures { photo: Some([11; 32]), banner: None } };
    let want = Want { server, have: [(me, 12), (them, 300)].into(), invite: Some(invite) };
    let out = PutOut { pass: pass.clone(), by: me, sig: vec![13; 64] };
    let person = Person { key: them, name: "Bo".into(), address: Some(vec![14]) };
    let tag = [4; 8];
    let status = Status { words: "hi".into(), playing: Some("a game".into()), listening: None };
    [
        line("hello", &Frame::Hello { address: vec![14], wants: vec![want] }),
        line("events", &Frame::Events { server, events: vec![event.clone()] }),
        line("peers", &Frame::Peers(vec![(them, vec![14])])),
        line("talks", &Frame::Talks(vec![(channel, 15)])),
        line("letters", &Frame::Letters(vec![Letter { event, to: vec![them] }])),
        line("got", &Frame::Got(vec![channel])),
        line(
            "friend ask",
            &Frame::Friend(Friending::Ask { look: look.clone(), words: "hi".into(), proof: Some([16; 16]) }),
        ),
        line("friend yes", &Frame::Friend(Friending::Yes { look, pass: [17; 32], shown: Some([18; 32]) })),
        line("friend no", &Frame::Friend(Friending::No)),
        line("guest knock", &Frame::Guest(GuestSaid::Knock { proof: [16; 16], name: "Cy".into(), address: vec![14] })),
        line(
            "guest welcome",
            &Frame::Guest(GuestSaid::Welcome { pass: pass.clone(), server: "S".into(), channel: "C".into() }),
        ),
        line("guest refused", &Frame::Guest(GuestSaid::Refused(Refusal::Ended))),
        line("guest full", &Frame::Guest(GuestSaid::Refused(Refusal::Full))),
        line("guest show", &Frame::Guest(GuestSaid::Show { pass, name: "Cy".into(), address: vec![14] })),
        line("guest people", &Frame::Guest(GuestSaid::People(vec![person]))),
        line("guest out", &Frame::Guest(GuestSaid::PutOut(out))),
        line("here", &Datagram::Here(VoiceSpot { server, channel, muted: true, deafened: false })),
        line("gone", &Datagram::Gone),
        line("audio", &Datagram::Audio { channel: tag, number: 300, packet: vec![19] }),
        line("sharing", &Datagram::Sharing { channel: tag, share: 20 }),
        line("share over", &Datagram::ShareOver),
        line("watch", &Datagram::Watch { share: 20, arrived: 300, key_wanted: true }),
        line("unwatch", &Datagram::Unwatch),
        line("share audio", &Datagram::ShareAudio { share: 20, number: 300, packet: vec![19] }),
        line("sound", &Datagram::Sound { channel: tag, sound: [21; 32], number: 300 }),
        line("status", &Datagram::Status(status)),
        line("bird", &Frame::Bird(Bird::default().with(Part::Hat, 2))),
        line("mood", &Datagram::Mood(Mood::Busy)),
        line("read", &Frame::Read { place: server, reads: vec![(channel, 300)] }),
        line("read heard", &Frame::ReadHeard(vec![channel])),
    ]
    .into()
}

fn written_down() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/compat")
}

#[test]
fn messages_look_as_in_every_release_since() {
    let now = messages();
    assert_eq!(now.len(), 30, "two have the same name");
    for file in fs::read_dir(written_down()).into_iter().flatten().map(|file| file.unwrap().path()) {
        for line in fs::read_to_string(&file).unwrap().lines() {
            let (name, bytes) = line.split_once(": ").unwrap();
            assert_eq!(now.get(name).map(String::as_str), Some(bytes), "{name}, as in {}", file.display());
        }
    }
}

#[test]
#[ignore = "for a release: adds a file to the repository"]
fn leave_the_messages() {
    let file = written_down().join(format!("{}.txt", env!("CARGO_PKG_VERSION")));
    assert!(!file.exists(), "that version has one: raise the version first");
    fs::create_dir_all(written_down()).unwrap();
    let lines: String = messages().iter().map(|(name, bytes)| format!("{name}: {bytes}\n")).collect();
    fs::write(file, lines).unwrap();
}
